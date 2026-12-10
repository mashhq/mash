import sys
import threading
import time
from datetime import UTC, datetime

import numpy as np
import orjson
import pytest
from pydantic import ValidationError

from mash import insights
from mash.insights.analysis.fit import clusters, topics, vocabulary
from mash.insights.analysis.models import (
    AnalysisOptions,
    AnalysisRequest,
    EmbeddingBatch,
    EmbeddingVector,
    UnitRef,
)
from mash.insights.analysis.runtime import invoke
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.worker import execute
from mash.insights.models import Chat, Dataset, Message, Source, Turn
from mash.insights.reports.models import (
    Definition,
    GetReport,
    RefreshReport,
    ReportInspectRequest,
    ReportRequest,
)
from mash.insights.reports.service import execute as report_execute
from mash.insights.reports.service import inspect
from mash.insights.reports.store import ReportStore


@pytest.fixture
def corpus():
    source = Source(
        id="laptop",
        node="Laptop",
        revision=1,
        record_revision="r1",
        schema_version=68,
        coverage="complete",
    )
    texts = [
        "apple orchard fruit picking harvest tree",
        "apple fruit orchard harvest tree growing",
        "orange fruit orchard citrus harvest picking",
        "database query sqlite transaction index table",
        "database sqlite query table index joins",
        "database sql transaction table query rows",
        "jazz piano music rhythm concert song",
        "jazz music piano melody song concert",
        "music piano jazz rhythm melody instrument",
    ]
    return Dataset(
        source_revision="topics-fixture",
        sources=[source],
        chats=[
            Chat(
                source_id="laptop",
                id=str(index),
                agent="codex",
                title=text.split()[0],
                project="test",
            )
            for index, text in enumerate(texts)
        ],
        turns=[
            Turn(
                source_id="laptop",
                id=str(index),
                chat_id=str(index),
                boundary="start",
                closed=True,
            )
            for index in range(9)
        ],
        messages=[
            Message(
                source_id="laptop",
                id=str(index),
                chat_id=str(index),
                turn_id=str(index),
                ordinal=0,
                role="user",
                content=text,
                created_at=1735689600000 + index * 86400000,
            )
            for index, text in enumerate(texts)
        ],
    )


def test_scope_dates_source_identity_and_no_tool_text(corpus):
    corpus.messages.append(
        Message(
            source_id="laptop",
            id="tool",
            chat_id="0",
            ordinal=1,
            role="tool",
            content="MUST NOT ENTER ANALYSIS",
        )
    )
    scope = insights.AnalysisScope(
        chats=(insights.ChatRef(source_id="laptop", chat_id="0"),),
        start=datetime(2025, 1, 1, tzinfo=UTC),
        end=datetime(2025, 1, 2, tzinfo=UTC),
    )
    selected = prepare(corpus, AnalysisOptions(action="prepare", selection=scope))
    assert len(selected.units) == 1
    assert "MUST NOT" not in selected.units[0].content
    assert selected.coverage.selected_messages == 1
    empty = prepare(
        corpus,
        AnalysisOptions(action="preview", selection=insights.AnalysisScope(chats=())),
    )
    assert empty.coverage.selected_units == 0
    with pytest.raises(insights.AnalyticsError, match="unavailable"):
        prepare(
            corpus,
            AnalysisOptions(
                action="preview",
                selection=insights.AnalysisScope(
                    chats=(insights.ChatRef(source_id="wrong", chat_id="0"),)
                ),
            ),
        )
    with pytest.raises(ValidationError, match="time zone"):
        insights.AnalysisScope(start=datetime(2025, 1, 1))


def test_canonical_dialogue_projection_matches_selected_reader(corpus):
    corpus.messages[0].dialogue_text = "actual user question"
    corpus.messages[0].content = "actual user question\nTOOL OUTPUT"
    corpus.messages[1].dialogue_text = ""
    corpus.messages[1].content = "TOOL OUTPUT ONLY"
    corpus.messages[1].created_at = None
    selected_dataset = corpus.model_copy(deep=True)
    selected_dataset.messages = [
        message.model_copy(update={"content": message.dialogue_text or message.content})
        for message in corpus.messages
        if message.dialogue_text != ""
    ]
    for message in selected_dataset.messages:
        message.dialogue_text = None
    for selection in (
        insights.AnalysisScope(),
        insights.AnalysisScope(start=datetime(2025, 1, 1, tzinfo=UTC)),
    ):
        options = AnalysisOptions(action="prepare", selection=selection)
        full = prepare(corpus, options)
        pushed_down = prepare(selected_dataset, options)
        assert full == pushed_down
        assert full.units[0].content == "actual user question"
        assert full.coverage.unknown_time_messages == 0
        assert all("TOOL OUTPUT" not in unit.content for unit in full.units)


def test_role_selection_matches_pushdown_and_counts_unknown_times(corpus):
    corpus.messages[0].role = "assistant"
    corpus.messages.append(
        Message(
            source_id="laptop",
            id="unknown",
            chat_id="1",
            ordinal=1,
            role="assistant",
            content="unknown date",
        )
    )
    options = AnalysisOptions(
        action="preview",
        selection=insights.AnalysisScope(start=datetime(2025, 1, 1, tzinfo=UTC)),
    )
    full = prepare(corpus, options)
    corpus.messages = [message for message in corpus.messages if message.role == "user"]
    pushed = prepare(corpus, options)
    assert full.coverage == pushed.coverage
    assert full.coverage.selected_units == 8
    assert full.coverage.unknown_time_messages == 0


def test_sampling_is_repeatable_and_budgets_are_explicit(corpus):
    options = AnalysisOptions(action="prepare", sample_size=4, seed=17)
    first, second = prepare(corpus, options), prepare(corpus, options)
    assert first.units == second.units
    assert first.coverage.sampled_out_units == 5
    assert first.coverage.attempted_units == 4
    with pytest.raises(insights.AnalyticsError, match="narrow"):
        prepare(
            corpus,
            AnalysisOptions(
                action="prepare", limits=insights.AnalysisLimits(max_units=2)
            ),
        )


def test_topic_mixtures_evidence_chart_and_count_validation(corpus):
    options = AnalysisOptions(action="topics", topic_count=3, seed=42)
    result = topics(prepare(corpus, options), options)
    assert all(topic.weighted_units is not None for topic in result.topics)
    assert sum(
        topic.weighted_units
        for topic in result.topics
        if topic.weighted_units is not None
    ) == pytest.approx(9)
    for row in range(9):
        assert sum(
            weights[row] for weights in result.topic_weights.values()
        ) == pytest.approx(1)
    assert {word for topic in result.topics for word in topic.keywords} >= {
        "database",
        "piano",
        "fruit",
    }
    _, words = vocabulary(["the apple and orchard", "the database and query"])
    assert not {"the", "and"} & set(words)
    page = result.members(result.topics[0].id, limit=2)
    assert len(page.members) == 2 and page.next_cursor
    next_page = result.members(result.topics[0].id, limit=2, cursor=page.next_cursor)
    assert page.members[0].ref != next_page.members[0].ref
    with pytest.raises(insights.AnalyticsError, match="another"):
        result.members(result.topics[1].id, cursor=page.next_cursor)
    table = result.table()
    assert table.vega_lite is not None
    assert table.vega_lite["encoding"]["x"]["title"] is None
    assert table.vega_lite["encoding"]["y"]["title"] == "Chat contribution"
    assert (
        table.vega_lite
        == table.chart(
            kind="bar", x="label", y="weighted_units", color="label", title="Themes"
        ).to_dict()
    )
    assert table.vega_lite["data"]["values"][0]["__mash_row"] == 0
    assert (
        "<svg"
        in result.timeline()
        .chart(kind="stacked_area", x="period", y="weighted_units", color="label")
        .to_svg()
    )
    with pytest.raises(insights.AnalyticsError, match="between 1 and 9"):
        topics(prepare(corpus, options), options.model_copy(update={"topic_count": 10}))


def embeddings(prepared):
    return EmbeddingBatch(
        recipe="test-semantic-v1",
        device="cpu",
        model="test",
        dimensions=3,
        vectors=[
            EmbeddingVector(
                fingerprint=unit.fingerprint,
                values=[
                    float(int(unit.ref.chat_id) // 3 == group) for group in range(3)
                ],
            )
            for unit in prepared.units
        ],
    )


def test_clusters_semantic_vectors_noise_and_identity(corpus):
    options = AnalysisOptions(action="clusters", group_count=3)
    prepared = prepare(corpus, options)
    result = clusters(prepared, options, embeddings(prepared))
    assert sorted(group.unit_count for group in result.clusters) == [3, 3, 3]
    assert len(result.membership) == 9
    assert result.provenance.embedding_recipe == "test-semantic-v1"
    assert len(result.map(max_points=2).rows) == 2
    assert result.map(max_points=2).truncated
    spec = result.map(max_points=2).vega_lite
    assert spec is not None
    assert spec["encoding"]["x"]["axis"] is None
    assert spec["encoding"]["y"]["axis"] is None
    assert spec["mark"]["filled"]
    assert spec["encoding"]["color"]["scale"]["domain"] == [
        group.id for group in result.clusters
    ]
    auto = clusters(
        prepared,
        options.model_copy(update={"group_count": "auto"}),
        embeddings(prepared),
    )
    assert sum(group.unit_count for group in auto.clusters) + auto.ungrouped_count == 9
    assert auto.ungrouped_count == 9
    with pytest.raises(insights.AnalyticsError, match="installed"):
        clusters(prepared, options, None)
    batch = embeddings(prepared)
    batch.vectors[0].fingerprint = "wrong"
    with pytest.raises(insights.AnalyticsError, match="identities"):
        clusters(prepared, options, batch)


@pytest.mark.parametrize("action", ["prepare", "preview", "topics", "clusters"])
def test_source_warnings_survive_analysis(corpus, action):
    warning = "Selected text represents NUL characters with ␀."
    corpus.warnings = [warning]
    options = AnalysisOptions(action=action, topic_count=3, group_count=3)
    prepared = prepare(corpus, options)
    result = execute(
        AnalysisRequest(
            operation="analysis",
            dataset=corpus,
            request=options,
            embedding_batch=embeddings(prepared) if action == "clusters" else None,
        )
    )
    assert result.warnings.count(warning) == 1
    result.warnings.append("Changed result")
    assert corpus.warnings == [warning]


def test_automatic_group_count_is_bounded(corpus, monkeypatch):
    options = AnalysisOptions(action="clusters")
    prepared = prepare(corpus, options)
    prepared.units = [
        prepared.units[0].model_copy(
            update={
                "ref": UnitRef(source_id="laptop", chat_id=str(index)),
                "fingerprint": str(index),
            }
        )
        for index in range(51)
    ]

    class ManyGroups:
        def fit_predict(self, vectors):
            return np.arange(len(vectors))

    monkeypatch.setattr(
        "mash.insights.analysis.fit.HDBSCAN", lambda **kwargs: ManyGroups()
    )
    batch = embeddings(prepared)
    for index, vector in enumerate(batch.vectors):
        vector.values = [1.0, float(index), 0.0]
    with pytest.raises(insights.AnalyticsError, match="more than 50"):
        clusters(prepared, options, batch)


def test_sdk_native_work_is_cancellable_and_times_out(corpus, analysis_session):
    cancelled = threading.Event()
    cancelled.set()
    with analysis_session(dataset=corpus) as session:
        with pytest.raises(insights.AnalyticsError, match="cancelled"):
            session.topics(topic_count=3, cancel_event=cancelled)
        with pytest.raises(insights.AnalyticsError, match="time limit"):
            session.topics(topic_count=3, limits=insights.AnalysisLimits(timeout_ms=1))
        result = session.topics(topic_count=3)
    assert result.coverage.analysed_units == 9
    assert 0 < len(result.members(result.topics[0].id).members) <= 9
    assert all(
        member.weight is not None and member.weight > 0
        for member in result.members(result.topics[0].id).members
    )
    started = time.monotonic()
    with pytest.raises(insights.AnalyticsError, match="time limit"):
        invoke(
            [sys.executable, "-c", "import time; time.sleep(20)"],
            b"",
            deadline=started + 0.1,
            cancel_event=None,
            maximum=100,
        )
    assert time.monotonic() - started < 2
    with pytest.raises(insights.AnalyticsError, match="byte limit"):
        invoke(
            [sys.executable, "-c", "import sys; sys.stdout.write('x' * 1000000)"],
            b"",
            deadline=time.monotonic() + 2,
            cancel_event=None,
            maximum=100,
        )
    # Diagnostics, however long, are no part of the answer.
    assert (
        invoke(
            [
                sys.executable,
                "-c",
                "import sys; sys.stderr.write('x' * 1000000); sys.stdout.write('ok')",
            ],
            b"",
            deadline=time.monotonic() + 5,
            cancel_event=None,
            maximum=100,
        )
        == b"ok"
    )
    with pytest.raises(insights.AnalyticsError, match="mash models install"):
        invoke(
            [
                sys.executable,
                "-c",
                'import sys; print(\'{"error":{"kind":"models_missing",'
                '"message":"Run mash models install"}}\', file=sys.stderr); '
                "sys.exit(1)",
            ],
            b"",
            deadline=time.monotonic() + 2,
            cancel_event=None,
            maximum=1000,
        )


def test_sdk_analysis_uses_current_service_result(corpus, monkeypatch):
    calls = []

    def respond(payload, response, **bounds):
        calls.append(payload.request)
        return execute(
            AnalysisRequest(
                operation="analysis", dataset=corpus, request=payload.request
            )
        )

    monkeypatch.setattr("mash.insights.source.request", respond)
    with insights.connect() as session:
        assert calls == []
        first = session.preview_analysis(text="user")
        corpus.source_revision = "new-revision"
        second = session.preview_analysis(text="dialogue")
        assert first.source_revision != second.source_revision
        assert len(calls) == 2


def test_analysis_process_and_saved_definitions_do_not_persist_results(
    corpus, tmp_path
):
    options = AnalysisOptions(action="topics", topic_count=3)
    response = execute(
        AnalysisRequest(operation="analysis", dataset=corpus, request=options)
    )
    assert response.kind == "topics"
    store = ReportStore(tmp_path)
    saved = store.save(Definition(name="Themes", analysis=options))
    action = RefreshReport(
        action="refresh", id=saved.id, expected_revision=saved.revision
    )
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=action), tmp_path
    )
    refreshed = report_execute(
        ReportRequest(
            operation="report",
            dataset=corpus,
            request=action,
            resolved_analysis=inspected.resolved_analysis,
            resolved_revision=inspected.resolved_revision,
        ),
        tmp_path,
    )
    assert refreshed.reports[0].result is not None
    assert store.get(saved.id).result is None
    stored = orjson.loads((tmp_path / f"{saved.id}.json").read_bytes())
    assert "result" not in stored
    assert "orchard" not in (tmp_path / f"{saved.id}.json").read_text()
    with pytest.raises(ValidationError, match="exactly one"):
        Definition(name="ambiguous", sql="SELECT 1", analysis=options)


def test_inspected_analysis_cannot_turn_into_sql_before_refresh(corpus, tmp_path):
    store = ReportStore(tmp_path)
    saved = store.save(
        Definition(
            name="Themes",
            refresh="on_open",
            analysis=AnalysisOptions(action="topics", topic_count=3),
        )
    )
    action = GetReport(action="get", id=saved.id)
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=action), tmp_path
    )
    store.save(
        Definition(name="Count", sql="SELECT count(*) FROM chats", refresh="on_open"),
        report_id=saved.id,
        expected_revision=saved.revision,
    )
    with pytest.raises(insights.AnalyticsError, match="changed"):
        report_execute(
            ReportRequest(
                operation="report",
                dataset=corpus,
                request=action,
                resolved_analysis=inspected.resolved_analysis,
                resolved_revision=inspected.resolved_revision,
            ),
            tmp_path,
        )


def test_chart_reserved_row_identity_and_readable_agent_labels(result_fixture):
    reserved = result_fixture([("__mash_row", "BIGINT"), ("y", "BIGINT")], [[1, 2]])
    with pytest.raises(insights.AnalyticsError, match="reserved"):
        reserved.chart(kind="bar", x="__mash_row", y="y")
    agents = result_fixture([("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 9]])
    chart = agents.chart(kind="bar", x="agent", y="n").to_dict()
    assert '"codex":"Codex"' in chart["config"]["axis"]["labelExpr"]
