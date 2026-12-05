import threading
import time
from datetime import UTC, datetime

import pytest
from pydantic import ValidationError

from mash.insights import AnalysisScope, AnalyticsError, connect
from mash.insights.analysis.models import AnalysisCoverage, AnalysisPreview
from mash.insights.models import Message, SnapshotScope
from mash.insights.selection import canonical_scope, select_snapshot
from mash.insights.source import read_snapshot


def test_scope_accepts_iso_dates_and_lists():
    scope = AnalysisScope.model_validate(
        {"projects": ["mash"], "start": "2025-01-01T01:00:00+01:00"}
    )
    assert scope.projects == ("mash",)
    assert canonical_scope(scope).start == 1735689600000
    for invalid in ["2025-01-01", "2025-01-01T00:00:00", 1735689600000]:
        with pytest.raises(ValidationError):
            AnalysisScope.model_validate({"start": invalid})


def test_connection_scope_filters_catalogue_and_preserves_bounds(snapshot):
    snapshot.chats[0].updated_at = 1735800000000
    scope = AnalysisScope(projects=("mash",), agents=("codex",))
    with connect(snapshot=snapshot, scope=scope) as session:
        result = session.sql("SELECT source_id, id FROM chats")
        assert result.rows == [["laptop", "same-chat"]]
        assert result.provenance.scope == canonical_scope(scope)
        assert session.sql("SELECT count(*) AS n FROM evidence").rows == [[1]]
        assert session.sql("SELECT count(*) AS n FROM memories").rows == [[1]]
        assert session.sql("SELECT epoch_ms(updated_at) FROM chats").rows == [
            [1735800000000]
        ]
    assert len(snapshot.chats) == 2
    with connect(snapshot=snapshot) as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]


def test_scope_is_source_qualified_and_retains_all_roles(snapshot):
    message = snapshot.messages[0]
    snapshot.messages.append(
        message.model_copy(
            update={
                "source_id": "server",
                "turn_id": None,
                "role": "tool",
                "content": "result",
            }
        )
    )
    selection = SnapshotScope(sources=["server"])
    selected = select_snapshot(snapshot, selection)
    assert [(m.source_id, m.role) for m in selected.messages] == [("server", "tool")]
    assert selected.memories == []
    assert selected.evidence == []
    assert selected.turns == []
    selected.messages[0].content = "changed"
    assert snapshot.messages[1].content == "result"


def test_scope_time_boundaries_and_unknown_coverage(snapshot):
    start = snapshot.messages[0].created_at
    snapshot.messages.extend(
        [
            snapshot.messages[0].model_copy(
                update={
                    "id": "end",
                    "ordinal": 1,
                    "created_at": start + 1000,
                }
            ),
            snapshot.messages[0].model_copy(
                update={
                    "id": "unknown",
                    "ordinal": 2,
                    "created_at": None,
                }
            ),
        ]
    )
    scope = AnalysisScope(
        start=datetime.fromtimestamp(start / 1000, UTC),
        end=datetime.fromtimestamp(start / 1000 + 1, UTC),
    )
    with connect(snapshot=snapshot, scope=scope) as session:
        result = session.sql("SELECT id FROM messages")
    assert result.rows == [["m1"]]
    assert result.provenance.excluded_undated_messages == 1
    assert any("unknown times" in warning for warning in result.warnings)


def test_subagent_and_empty_scope_filters(snapshot):
    snapshot.chats[0].is_subagent = True
    with connect(snapshot=snapshot, exclude_subagents=True) as session:
        assert session.sql("SELECT count(*) FROM messages").rows == [[0]]
        assert session.sql("SELECT count(*) FROM memories").rows == [[0]]
    with connect(snapshot=snapshot, scope=AnalysisScope(chats=())) as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[0]]


def test_scoped_snapshot_cannot_claim_different_coverage(snapshot):
    scoped = select_snapshot(snapshot, SnapshotScope(sources=["laptop"]))
    with pytest.raises(AnalyticsError, match="already has a scope"):
        select_snapshot(scoped, SnapshotScope(sources=["server"]))
    assert scoped.scope is not None
    assert select_snapshot(scoped, scoped.scope) == scoped


def test_scoped_source_uses_stdin_and_checks_response(snapshot, monkeypatch):
    scope = SnapshotScope(projects=["mash"], exclude_subagents=True)
    selected = select_snapshot(snapshot, scope)
    commands = []

    def invoke(command, payload, **kwargs):
        commands.append(command)
        assert SnapshotScope.model_validate_json(payload) == scope
        return selected.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.analysis.runtime.invoke", invoke)
    result = read_snapshot("mash", None, scope=scope)
    assert result == selected
    assert commands == [["mash", "query", "--analytics-scope"]]
    selected.scope = None
    with pytest.raises(AnalyticsError, match="different scope"):
        read_snapshot("mash", None, scope=scope)


def test_cancelled_source_is_not_started():
    cancel = threading.Event()
    cancel.set()
    with connect(executable="should-not-be-started") as session:
        with pytest.raises(AnalyticsError) as error:
            session.sql("SELECT 1", cancel_event=cancel)
    assert error.value.code == "cancelled"


def test_scoped_analysis_and_sql_share_pinned_snapshot(snapshot, monkeypatch):
    captured = []

    def run(request, **kwargs):
        captured.append(request.snapshot)
        return AnalysisPreview(
            snapshot_id=request.snapshot.snapshot_id,
            unit="chat",
            text="user",
            sources=request.snapshot.sources,
            coverage=AnalysisCoverage(
                selected_units=1,
                empty_units=0,
                eligible_units=1,
                sampled_out_units=0,
                attempted_units=1,
            ),
        )

    monkeypatch.setattr("mash.insights.sdk.runtime.run", run)
    with connect(
        snapshot=snapshot, scope=AnalysisScope(sources=("laptop",))
    ) as session:
        session.preview_analysis()
        result = session.sql("SELECT count(*) FROM messages")
    assert captured[0].snapshot_id == result.provenance.snapshot_id
    assert len(captured[0].chats) == 1


def test_expired_source_deadline(tmp_path):
    import sys

    # A directly executable interpreter avoids leaving a shell child behind.
    with pytest.raises(AnalyticsError) as error:
        read_snapshot(sys.executable, None, deadline=time.monotonic() - 1)
    assert error.value.code == "source_timeout"


def test_activity_sessions_gap_threshold_and_unknown_dates(snapshot):
    first = snapshot.messages[0]
    base = first.created_at
    # Reverse chronological input and a duplicate timestamp check stable grouping.
    offsets = [3600001, 1800000, 0, 0, None]
    snapshot.messages = [
        Message(
            source_id="laptop",
            chat_id="same-chat",
            id=f"m{i}",
            ordinal=i,
            role="user",
            content="event",
            created_at=base + offset if offset is not None else None,
        )
        for i, offset in enumerate(offsets)
    ]
    with connect(snapshot=snapshot) as session:
        result = session.activity_sessions(idle_minutes=30)
    columns = [column.name for column in result.columns]
    rows = [dict(zip(columns, row, strict=True)) for row in result.rows]
    assert [row["elapsed_minutes"] for row in rows] == [30.0, 0.0]
    assert [row["message_count"] for row in rows] == [3, 1]
    assert [row["session_number"] for row in rows] == [1, 2]
    assert rows[0]["machine"] == "laptop"
    assert any(
        "1 messages with unknown times" in warning for warning in result.warnings
    )


@pytest.mark.parametrize("idle", [0, -1, float("nan"), float("inf"), True, "30"])
def test_activity_sessions_reject_invalid_idle_thresholds(snapshot, idle):
    with connect(snapshot=snapshot) as session, pytest.raises(ValidationError):
        session.activity_sessions(idle_minutes=idle)


def test_activity_sessions_keep_machine_identity_and_clipped_dates(snapshot):
    snapshot.messages.append(
        snapshot.messages[0].model_copy(
            update={
                "source_id": "server",
                "turn_id": None,
            }
        )
    )
    with connect(snapshot=snapshot) as session:
        result = session.activity_sessions()
    assert len(result.rows) == 2
    assert [row[0] for row in result.rows] == ["laptop", "server"]
    assert [row[2] for row in result.rows] == [1, 1]
    snapshot.messages[0].created_at = None
    with connect(
        snapshot=snapshot, scope=AnalysisScope(sources=("laptop",))
    ) as session:
        result = session.activity_sessions()
    assert result.rows == []
    assert any("unknown times" in warning for warning in result.warnings)


def test_column_batches_preserve_nulls_unicode_and_millisecond_times(snapshot):
    from mash.insights.engine import LOAD_BATCH_SIZE

    base = snapshot.messages[0]
    snapshot.evidence = []
    snapshot.messages = [
        base.model_copy(
            update={
                "id": str(index),
                "ordinal": index,
                "content": "你好\nquote ' and \"" if index % 2 else "",
                "created_at": index - 1000 if index % 2 else None,
            }
        )
        for index in range(LOAD_BATCH_SIZE + 3)
    ]
    with connect(snapshot=snapshot) as session:
        result = session.sql("""
            SELECT ordinal, content, epoch_ms(created_at) AS time
            FROM messages ORDER BY ordinal DESC LIMIT 3
        """)
    assert result.rows == [
        [m.ordinal, m.content, m.created_at] for m in snapshot.messages[-3:][::-1]
    ]


def test_activity_duration_converts_source_milliseconds_once(snapshot):
    base = snapshot.messages[0]
    snapshot.messages.append(
        base.model_copy(
            update={
                "id": "later",
                "ordinal": 1,
                "created_at": base.created_at + 596,
            }
        )
    )
    with connect(snapshot=snapshot) as session:
        result = session.activity_sessions()
    duration = [column.name for column in result.columns].index("elapsed_minutes")
    assert result.rows[0][duration] == 596 / 60000
