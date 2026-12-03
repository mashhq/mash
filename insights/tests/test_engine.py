import threading
from typing import cast

import pytest
from pydantic import ValidationError

from mash.insights import AnalyticsError, Limits, connect
from mash.insights.models import Chat, Provenance, Scalar


def test_real_sql_parameters_dates_and_source_scoped_joins(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            """
            SELECT c.agent, count(m.id) AS messages, min(c.started_at) AS started
            FROM chats c LEFT JOIN messages m
            ON c.source_id=m.source_id AND c.id=m.chat_id
            WHERE c.project=$project GROUP BY c.agent ORDER BY c.agent
        """,
            {"project": "mash"},
        )
        assert result.rows == [
            ["claude-code", 0, "2025-01-01T00:00:00+00:00"],
            ["codex", 1, "2025-01-01T00:00:00+00:00"],
        ]
        assert result.provenance.snapshot_id == "fixture-v1"
        assert isinstance(result.provenance, Provenance)
        assert result.provenance.parameters == {"project": "mash"}
        assert not result.truncated
        assert session.describe("chats").columns[0].name == "source_id"
        assert "evidence" in session.tables()


@pytest.mark.parametrize(
    "sql",
    [
        "DROP TABLE chats",
        "DELETE FROM chats",
        "CREATE TABLE x AS SELECT 1",
        "SET enable_external_access=true",
        "INSTALL httpfs",
        "LOAD httpfs",
        "COPY chats TO '/tmp/mash.insights-escape.csv'",
        "ATTACH '/etc/passwd' AS stolen",
        "SELECT 1; SELECT 2",
        "PRAGMA enable_profiling",
        "CALL checkpoint()",
    ],
)
def test_rejects_non_select(snapshot, sql):
    with connect(snapshot=snapshot) as session:
        with pytest.raises(AnalyticsError, match="read-only"):
            session.sql(sql)
        assert session.sql("select count(*) AS n from chats").rows == [[2]]


@pytest.mark.parametrize(
    "sql",
    [
        "SELECT * FROM read_csv('/etc/passwd')",
        "SELECT * FROM read_text('/etc/passwd')",
        "SELECT * FROM read_parquet('https://example.com/data.parquet')",
        "SELECT * FROM glob('/home/*')",
        "SELECT * FROM sqlite_scan('/etc/passwd', 'x')",
        "SELECT * FROM query('DELETE FROM chats')",
        "SELECT * FROM python_frame",
        "SELECT getenv('HOME')",
    ],
)
def test_external_reads_extensions_and_nested_mutations_fail(snapshot, sql):
    with connect(snapshot=snapshot) as session:
        with pytest.raises(AnalyticsError):
            session.sql(sql)


def test_parameter_is_never_executed(snapshot):
    with connect(snapshot=snapshot) as session:
        assert session.sql(
            "SELECT $value AS v", {"value": "'; DROP TABLE chats;--"}
        ).rows == [["'; DROP TABLE chats;--"]]


def test_row_and_byte_limits_report_truncation(snapshot):
    with connect(snapshot=snapshot) as session:
        assert session.sql(
            "SELECT range AS n FROM range(4)", limits=Limits(max_rows=3)
        ).rows == [[0], [1], [2]]
        assert session.sql(
            "SELECT range AS n FROM range(4)", limits=Limits(max_rows=3)
        ).truncated
        assert not session.sql(
            "SELECT range AS n FROM range(3)", limits=Limits(max_rows=3)
        ).truncated
        result = session.sql(
            "SELECT repeat('x', 2048) AS text", limits=Limits(max_bytes=1024)
        )
        assert result.truncated and result.rows == []


def test_timeout_and_cancellation_leave_session_usable(snapshot):
    with connect(snapshot=snapshot) as session:
        with pytest.raises(AnalyticsError) as error:
            session.sql(
                "SELECT sum(a.range*b.range) AS n "
                "FROM range(10000000) a, range(10000000) b",
                limits=Limits(timeout_ms=10),
            )
        assert error.value.code == "timeout"
        event = threading.Event()
        timer = threading.Timer(0.02, event.set)
        timer.start()
        try:
            with pytest.raises(AnalyticsError) as error:
                session.sql(
                    "SELECT sum(a.range*b.range) AS n "
                    "FROM range(10000000) a, range(10000000) b",
                    cancel_event=event,
                )
            assert error.value.code == "cancelled"
        finally:
            timer.join()
        assert session.sql("SELECT 1 AS n").rows == [[1]]


def test_unsupported_values_and_duplicates_are_explicit(snapshot):
    with connect(snapshot=snapshot) as session:
        for sql in [
            "SELECT [1,2] AS n",
            "SELECT 'NaN'::DOUBLE AS n",
            "SELECT 1 AS n, 2 AS n",
        ]:
            with pytest.raises(AnalyticsError):
                session.sql(sql)
        assert session.sql("SELECT 9223372036854775807 AS n").rows == [
            ["9223372036854775807"]
        ]
        assert session.sql("SELECT 0.1234567890123456789 AS n").rows == [
            ["0.1234567890123456789"]
        ]


def test_snapshot_identity_and_closed_session(snapshot):
    snapshot.chats.append(Chat(source_id="laptop", id="same-chat", agent="codex"))
    with pytest.raises(AnalyticsError, match="Duplicate"):
        connect(snapshot=snapshot)
    snapshot.chats.pop()
    with connect(snapshot=snapshot) as session:
        pass
    with pytest.raises(AnalyticsError, match="closed"):
        session.sql("SELECT 1")


def test_parameters_and_limits_are_strict(snapshot):
    with connect(snapshot=snapshot) as session:
        with pytest.raises(ValidationError):
            session.sql("select $x", cast(dict[str, Scalar], {"x": [1]}))
        for value in (float("nan"), float("inf"), 2**64):
            with pytest.raises(ValueError):
                session.sql("select $x", {"x": value})
    with pytest.raises(ValidationError):
        Limits(max_rows=0)


def test_result_metadata_obeys_byte_limit(snapshot):
    with connect(snapshot=snapshot) as session:
        with pytest.raises(AnalyticsError) as error:
            session.sql(
                "SELECT 1 AS n /*" + "x" * 2000 + "*/", limits=Limits(max_bytes=1024)
            )
        assert error.value.code == "result_too_large"
