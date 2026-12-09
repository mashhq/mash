"""Timeline evidence, recurring phases and SDK/report lifecycle regressions."""

from datetime import UTC, datetime

import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus
from test_controls import batch, category_controls

from mash import insights
from mash.insights.analysis.models import (
    AnalysisCoverage,
    AnalysisOptions,
    AnalysisProvenance,
    Member,
    Topic,
    UnitRef,
)
from mash.insights.analysis.project_timeline import TimelineData
from mash.insights.analysis.results import TopicResult
from mash.insights.reports import Definition, ReportStore, refresh_report


@pytest.fixture
def topics(dataset):
    members = [
        Member(
            ref=UnitRef(source_id="laptop", chat_id="project-chat", turn_id=str(i)),
            title="Project work",
            first_message_id=f"message-{i}",
            timestamps=[day * 86_400_000, day * 86_400_000 + 1000] if day else [],
        )
        for i, day in enumerate([1, 1, 2, 4, None])
    ]
    weights = {"a": [0.8, 0.8, 0.3, 0.9, 0.5], "b": [0.2, 0.2, 0.7, 0.1, 0.5]}
    options = AnalysisOptions(action="topics", unit="turn")
    return TopicResult(
        run_id="run-1",
        unit="turn",
        text="user",
        units=members,
        topic_weights=weights,
        topics=[
            Topic(
                id=key,
                label=key.upper(),
                signature=f"theme-{key}",
                keywords=[key],
                weighted_units=sum(values),
                representative_units=[],
            )
            for key, values in weights.items()
        ],
        coverage=AnalysisCoverage(
            selected_units=5,
            empty_units=0,
            eligible_units=5,
            sampled_out_units=0,
            attempted_units=5,
            analysed_units=5,
            unknown_time_messages=1,
        ),
        provenance=AnalysisProvenance(
            operation="topics",
            source_revision=dataset.source_revision,
            sources=dataset.sources,
            executed_at="2026-12-05T00:00:00Z",
            run_id="run-1",
            request=options,
            input_fingerprint="canonical-v1",
            algorithm="fixture",
            software={},
        ),
    )


def test_recurring_overlapping_phases_and_grounded_focus_changes(topics):
    before = topics.model_dump_json()
    timeline = topics.project_timeline(interval="day")
    assert [(p.topic_id, p.start, p.end) for p in timeline.phases] == [
        ("a", "1970-01-02", "1970-01-04"),
        ("b", "1970-01-02", "1970-01-04"),
        ("a", "1970-01-05", "1970-01-06"),
    ]
    assert timeline.phases[0].unit_indices == [0, 1, 2]
    assert timeline.phases[0].activity[0].support == pytest.approx(1.6)
    assert timeline.phases[0].activity[0].share == pytest.approx(0.8)
    assert [(a.unit_count, a.chat_count) for a in timeline.activity] == [
        (2, 1),
        (1, 1),
        (1, 1),
    ]
    assert len(timeline.markers) == 1
    assert timeline.markers[0].period == "1970-01-03"
    assert timeline.markers[0].from_topic_id == "a"
    assert timeline.markers[0].to_topic_id == "b"
    assert timeline.markers[0].unit_indices == [0, 1, 2]
    assert [(g.start, g.end, g.label) for g in timeline.gaps] == [
        ("1970-01-04", "1970-01-05", "No analysed conversations")
    ]
    assert timeline.coverage.dated_units == 4
    assert timeline.coverage.undated_units == 1
    assert timeline.coverage.unknown_time_messages == 1
    assert topics.model_dump_json() == before


def test_standalone_reload_pages_exact_source_evidence(topics):
    timeline = topics.project_timeline(interval="day")
    restored = insights.ProjectTimeline.model_validate_json(timeline.model_dump_json())
    phase = restored.phases[0]
    page = restored.members(phase.id, limit=2)
    assert page.members == topics.units[:2]
    assert page.members[0].first_message_id == "message-0"
    assert (
        restored.members(phase.id, cursor=page.next_cursor).members == topics.units[2:3]
    )
    assert restored.provenance.sources == topics.provenance.sources
    assert restored.analysis_coverage == topics.coverage
    with pytest.raises(insights.AnalyticsError, match="absent"):
        restored.members("missing")
    payload = restored.model_dump()
    payload["phases"][0]["unit_indices"] = [99]
    with pytest.raises(ValidationError, match="indices"):
        insights.ProjectTimeline.model_validate(payload)


def test_opt_in_presentation_and_saved_labels(topics, tmp_path):
    assert topics.with_presentation().phases is None
    topics.provenance.request.timeline = insights.TimelineOptions(interval="day")
    measured = topics.with_presentation()
    phase = measured.phases.phases[0]
    presentation = insights.AnalysisPresentation(
        labels=[
            insights.DisplayLabel(signature=phase.id, label="Design work"),
        ]
    )
    store = ReportStore(tmp_path)
    saved = store.save(
        Definition(
            name="Project phases",
            analysis=topics.provenance.request,
            analysis_presentation=presentation,
        )
    )
    reopened = store.get(saved.id)
    updated = topics.with_presentation(reopened.definition.analysis_presentation)
    assert updated.phases.phases[0].id == phase.id
    assert updated.phases.phases[0].label == "Design work"
    assert updated.phases.phases[-1].label == "A"
    assert updated.topic_weights == topics.topic_weights
    restored = TopicResult.model_validate_json(updated.model_dump_json())
    assert (
        restored.project_timeline(interval="day").members(phase.id).members
        == topics.units[:3]
    )
    assert restored.phases is not None
    assert "units" not in restored.phases.model_dump()
    assert updated.charts["phases"].visualization.type == "range_bar"


@pytest.mark.parametrize("score_kind", ["cosine_similarity", "assignment"])
def test_category_and_assignment_support_counts_matching_units(topics, score_kind):
    topics.score_kind = score_kind
    topics.topic_weights = {"a": [1, 1, 0, 1, 0], "b": [0, 0, 1, 0, 0]}
    timeline = topics.project_timeline(interval="day")
    assert [p.topic_id for p in timeline.phases] == ["a", "b", "a"]
    assert [p.activity[0].support for p in timeline.phases] == [2, 1, 1]
    assert all(p.activity[0].share == 1 for p in timeline.phases)


def test_category_cosines_are_thresholded_without_normalization(topics):
    topics.score_kind = "cosine_similarity"
    topics.provenance.request.controls.category_threshold = 0.5
    topics.topic_weights["a"] = [0.8, 0.6, -0.2, 0.1, 0.1]
    topics.topic_weights["b"] = [0.7, 0.2, 0.9, 0.9, 0.1]
    timeline = topics.project_timeline(interval="day")
    assert timeline.phases[0].activity[0].support == 2
    assert timeline.phases[1].activity[0].support == 1
    assert timeline.phases[1].activity[0].share == 0.5
    assert topics.topic_weights["a"][2] == -0.2


def test_thresholds_unknown_dates_ties_and_selection(topics):
    assert len(topics.project_timeline(interval="day", min_units=2).phases) == 2
    assert len(topics.project_timeline(interval="day", min_share=0.85).phases) == 1
    topics.units[-1].timestamps = [10**30]
    assert topics.project_timeline().coverage.undated_units == 1
    topics.provenance.request.selection.start = datetime(1970, 1, 3, tzinfo=UTC)
    topics.provenance.request.selection.end = datetime(1970, 1, 5, tzinfo=UTC)
    timeline = topics.project_timeline(interval="day")
    assert [a.period for a in timeline.activity] == ["1970-01-03"]
    assert timeline.coverage.dated_units == 1
    topics.provenance.request.selection = insights.AnalysisScope()
    topics.topic_weights = {"a": [0.5] * 5, "b": [0.5] * 5}
    assert topics.project_timeline(interval="day").markers == []


def test_empty_and_bounded_timeline(topics, monkeypatch):
    monkeypatch.setattr("mash.insights.analysis.timeline_build.MAX_TIMELINE_ITEMS", 2)
    with pytest.raises(insights.AnalyticsError, match="10000"):
        topics.project_timeline(interval="day")
    topics.units = []
    topics.topic_weights = {"a": [], "b": []}
    timeline = topics.project_timeline()
    assert (
        timeline.phases == timeline.markers == timeline.gaps == timeline.activity == []
    )
    assert timeline.coverage.start is None and timeline.coverage.end is None
    assert timeline.chart().to_dict()["data"]["values"] == []


def test_calendar_months_and_sparse_century_gaps(topics):
    topics.units = topics.units[:1]
    topics.topic_weights = {"a": [1], "b": [0]}
    topics.units[0].timestamps = [
        int(datetime.fromisoformat(day).replace(tzinfo=UTC).timestamp() * 1000)
        for day in ["2024-02-29", "2024-03-01", "2124-03-01"]
    ]
    timeline = topics.project_timeline(interval="month")
    assert [(phase.start, phase.end) for phase in timeline.phases] == [
        ("2024-02-01", "2024-04-01"),
        ("2124-03-01", "2124-04-01"),
    ]
    assert len(timeline.activity) == 3
    assert timeline.phases[0].unit_indices == [0]
    assert len(timeline.gaps) == 1
    assert len(topics.project_timeline(interval="day").activity) == 3


def test_drawn_bands_end_after_last_observed_dialogue(topics):
    timeline = topics.project_timeline(interval="month")
    assert {(phase.start, phase.end) for phase in timeline.phases} == {
        ("1970-01-01", "1970-02-01")
    }
    # The record keeps the calendar bin; the chart stops after 5 January.
    assert {tuple(row[4:6]) for row in timeline.table().rows} == {
        ("1970-01-01", "1970-01-06")
    }
    stored = TimelineData.model_validate(timeline.model_dump(exclude={"units"}))
    assert {tuple(row[4:6]) for row in stored.table().rows} == {
        ("1970-01-01", "1970-02-01")
    }


def test_period_axis_counts_unit_periods(topics):
    chart = topics.timeline(interval="week").visualization
    assert chart is not None
    assert chart.y_title == "Weighted turn-weeks"


def test_duplicate_labels_preserve_separate_topic_lanes(topics):
    presentation = insights.AnalysisPresentation(
        labels=[
            insights.DisplayLabel(signature="theme-a", label="Work"),
            insights.DisplayLabel(signature="theme-b", label="Work"),
        ]
    )
    chart = topics.project_timeline(interval="day", presentation=presentation).chart()
    spec = chart.to_dict()
    assert spec["encoding"]["y"]["field"] == "topic_id"
    assert {row["topic_id"] for row in spec["data"]["values"]} == {"a", "b"}
    assert {row["topic_label"] for row in spec["data"]["values"]} == {"Work"}


def test_range_chart_exports_and_validation(topics, tmp_path):
    timeline = topics.project_timeline(interval="day")
    chart = timeline.chart()
    spec = chart.to_dict()
    assert spec["encoding"]["x"]["type"] == "temporal"
    assert spec["encoding"]["x"]["scale"]["type"] == "utc"
    assert spec["encoding"]["x2"]["field"] == "end"
    assert spec["encoding"]["y"]["field"] == "topic_id"
    assert spec["encoding"]["color"]["legend"] is None
    assert spec["height"] == {"step": 26}
    assert "label" in [tip["field"] for tip in spec["encoding"]["tooltip"]]
    for extension in ("svg", "png", "html"):
        path = tmp_path / f"timeline.{extension}"
        timeline.save(path)
        assert path.stat().st_size > 100
    assert "run-1" in (tmp_path / "timeline.svg").read_text()
    table = timeline.table()
    with pytest.raises(insights.AnalyticsError, match="temporal"):
        table.chart(kind="range_bar", x="start", y="label")
    with pytest.raises(insights.AnalyticsError, match="temporal"):
        table.chart(kind="range_bar", x="start", x_end="label", y="label")
    with pytest.raises(insights.AnalyticsError, match="categorical"):
        table.chart(kind="range_bar", x="start", x_end="end", y="unit_count")


def test_sdk_category_prepare_and_report_refresh(
    corpus, monkeypatch, tmp_path, analysis_session
):
    monkeypatch.setattr(
        "mash.insights.analysis.runtime.embed",
        lambda prepared, **kwargs: batch(prepared),
    )
    options = AnalysisOptions(
        action="topics",
        unit="chat",
        controls=category_controls(),
        timeline=insights.TimelineOptions(interval="day"),
    )
    store = ReportStore(tmp_path)
    report = store.save(Definition(name="Timeline", analysis=options))
    with analysis_session(dataset=corpus) as session:
        timeline = session.project_timeline(
            unit="chat",
            controls=category_controls(),
            interval="day",
            min_share=0.15,
            min_units=1,
        )
        refreshed = refresh_report(store, report, session)
    assert timeline.phases
    assert timeline.provenance.request.timeline == options.timeline
    assert timeline.provenance.request.limits.max_response_bytes == 8_000_000
    assert isinstance(refreshed.result, TopicResult)
    assert refreshed.result.phases is not None
    assert refreshed.result.phases.activity == timeline.activity
    with pytest.raises(ValidationError, match="topic analysis"):
        AnalysisOptions(action="prepare", timeline=insights.TimelineOptions())


def test_sdk_timeline_preserves_explicit_limits_and_topics_defaults(
    corpus, analysis_session
):
    limits = insights.AnalysisLimits(max_response_bytes=2_000_000)
    with analysis_session(dataset=corpus) as session:
        timeline = session.project_timeline(unit="chat", topic_count=2, limits=limits)
        topics = session.topics(unit="chat", topic_count=2)
    assert timeline.provenance.request.limits == limits
    assert topics.provenance.request.limits == insights.AnalysisLimits()
    # New SDK timelines require three units and twice an even topic share.
    assert (timeline.min_units, timeline.min_share) == (3, 1.0)
    assert topics.provenance.request.controls == insights.AnalysisControls.cleaned()
