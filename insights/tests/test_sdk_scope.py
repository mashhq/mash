from datetime import datetime

import pytest
from pydantic import ValidationError

from mash.insights import AnalysisScope, ChatRef, TurnRef
from mash.insights.analysis.scope import intersect
from mash.insights.models import QueryScope
from mash.insights.selection import canonical_scope, select_dataset


def test_scope_accepts_iso_dates_and_lists():
    scope = AnalysisScope.model_validate(
        {"projects": ["mash"], "start": "2025-01-01T01:00:00+01:00"}
    )
    assert scope.projects == ("mash",)
    assert canonical_scope(scope).start == 1735689600000
    for invalid in ["2025-01-01", "2025-01-01T00:00:00", 1735689600000]:
        with pytest.raises(ValidationError):
            AnalysisScope.model_validate({"start": invalid})


def test_intersection_preserves_both_filters():
    base = QueryScope(
        sources=["a", "b"],
        agents=["codex"],
        exporters=["reference", "other"],
        projects=["mash"],
        start=1000,
        end=5000,
        exclude_subagents=True,
    )
    result = intersect(
        base,
        AnalysisScope(
            sources=("b", "c"),
            exporters=("reference",),
            start=datetime.fromisoformat("1970-01-01T00:00:02+00:00"),
        ),
    )
    assert result.sources == ("b",)
    assert result.agents == ("codex",)
    assert result.exporters == ("reference",)
    assert result.projects == ("mash",)
    assert result.start is not None and result.end is not None
    assert result.start.timestamp() == 2
    assert result.end.timestamp() == 5
    assert result.exclude_subagents


def test_topics_intersect_and_pass_from_a_report_scope():
    from mash.insights.reflection.models import Period
    from mash.insights.reports.document_scope import Scope

    base = QueryScope(topics=["a" * 16, "b" * 16])
    assert intersect(base, AnalysisScope(topics=("b" * 16,))).topics == ("b" * 16,)
    assert intersect(base, AnalysisScope()).topics == ("a" * 16, "b" * 16)
    period = Period(
        start="2026-01-01T00:00:00+00:00",
        end="2026-02-01T00:00:00+00:00",
        time_zone="UTC",
    )
    scope = Scope(topics=["b" * 16, "a" * 16, "a" * 16])
    assert scope.selection(period).topics == ["a" * 16, "b" * 16]
    assert Scope().selection(period).topics is None
    subjects = Scope(subjects=["c" * 16]).selection(period)
    assert subjects.subjects == ["c" * 16]
    base = QueryScope(subjects=["c" * 16, "d" * 16])
    assert intersect(base, AnalysisScope(subjects=("d" * 16,))).subjects == ("d" * 16,)


@pytest.mark.parametrize("reverse", [False, True])
def test_chat_and_turn_intersection_is_source_qualified(reverse):
    chats = QueryScope(chats=[ChatRef(source_id="a", chat_id="same")])
    turns = AnalysisScope(
        turns=(
            TurnRef(source_id="a", chat_id="same", turn_id="t"),
            TurnRef(source_id="b", chat_id="same", turn_id="t"),
        )
    )
    assert chats.chats is not None
    result = (
        intersect(canonical_scope(turns), AnalysisScope(chats=tuple(chats.chats)))
        if reverse
        else intersect(chats, turns)
    )
    assert result.chats is None
    assert result.turns == (TurnRef(source_id="a", chat_id="same", turn_id="t"),)


def test_disjoint_dates_select_nothing():
    result = intersect(
        QueryScope(start=1000, end=2000),
        AnalysisScope(start=datetime.fromisoformat("1970-01-01T00:00:03+00:00")),
    )
    assert result.chats == ()
    assert result.turns is None and result.start is None and result.end is None


def test_dataset_selection_preserves_identity_revision_and_bounds(dataset):
    selected = select_dataset(dataset, QueryScope(agents=["codex"]))
    assert selected.source_revision == dataset.source_revision
    assert len(selected.chats) == 1
    assert selected.chats[0].started_at == dataset.chats[0].started_at
    assert len(selected.memories) == len(selected.evidence) == 1
    selected.sources[0].revision = 100
    assert dataset.sources[0].revision == 3


def test_empty_selection_stays_empty(dataset):
    selected = select_dataset(dataset, QueryScope(chats=[]))
    assert selected.chats == selected.messages == selected.turns == []
    assert selected.memories == selected.evidence == []


def test_exporter_selection_keeps_only_the_named_custom_namespace(dataset):
    original = dataset.chats[0].id
    identity = "custom:reference:session"
    dataset.chats[0].agent = "custom"
    dataset.chats[0].id = identity
    for item in [*dataset.messages, *dataset.turns, *dataset.evidence]:
        if item.source_id == "laptop" and item.chat_id == original:
            item.chat_id = identity
    chosen = select_dataset(dataset, QueryScope(exporters=["reference"]))
    assert [chat.id for chat in chosen.chats] == [identity]
    assert len(chosen.messages) == 1
    assert select_dataset(dataset, QueryScope(exporters=["other"])).messages == []
