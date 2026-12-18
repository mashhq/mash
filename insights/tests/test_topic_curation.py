import math

import pytest

from mash.insights import AnalysisControls, TopicOtherSummary, TopicQualification
from mash.insights.analysis.models import (
    AnalysisCoverage,
    AnalysisOptions,
    AnalysisProvenance,
    Member,
    ScoredMember,
    Topic,
    TopicTerm,
    UnitRef,
)
from mash.insights.analysis.qualification import qualify
from mash.insights.analysis.results import TopicResult
from mash.insights.errors import AnalyticsError


@pytest.fixture
def result(dataset):
    options = AnalysisOptions(
        action="topics",
        controls=AnalysisControls(
            qualification=TopicQualification(min_chats=2, min_weight=0.4)
        ),
    )
    units = [
        Member(
            ref=UnitRef(source_id=source, chat_id=f"chat-{index}"),
            title=f"Chat {index}",
            timestamps=[index * 86_400_000],
            first_message_id=f"message-{index}",
            project=f"project-{index % 2}",
            project_known=True,
        )
        for index, source in enumerate(["laptop", "server", "laptop", "server"])
    ]
    weights = {
        "a": [0.6, 0.1, 0.0, 0.3],
        "b": [0.1, 0.6, 0.0, 0.3],
        "c": [0.3, 0.3, 1.0, 0.4],
    }
    topics = [
        Topic(
            id=key,
            label=key,
            keywords=[key],
            terms=[TopicTerm(term=key, weight=0.5)],
            weighted_units=sum(values),
            representative_units=[],
            qualification=qualify(units, values, options),
            signature=key,
        )
        for key, values in weights.items()
    ]
    return TopicResult(
        run_id="original",
        unit="chat",
        text="user",
        topics=topics,
        units=units,
        topic_weights=weights,
        coverage=AnalysisCoverage(
            selected_units=4,
            empty_units=0,
            eligible_units=4,
            sampled_out_units=0,
            attempted_units=4,
            analysed_units=4,
            unclassified_units=2,
        ),
        provenance=AnalysisProvenance(
            operation="topics",
            source_revision=dataset.source_revision,
            sources=dataset.sources,
            executed_at="2026-12-05T00:00:00Z",
            run_id="original",
            request=options,
            input_fingerprint="canonical-fingerprint",
            algorithm="fixture",
            software={},
        ),
        unclassified=units[:2],
    )


def test_merge_sums_mixtures_requalifies_and_preserves_original(result):
    before = result.model_dump_json()
    merged = result.merge(["a", "b"], label="Installation")
    topic = merged.topics[0]
    assert merged.topic_weights[topic.id] == pytest.approx([0.7, 0.7, 0, 0.6])
    assert topic.weighted_units == pytest.approx(2)
    assert topic.qualification.status == "qualified"
    assert topic.qualification.chats == 3
    assert topic.qualification.projects == 2
    assert topic.qualification.days == 3
    assert topic.qualification.units == 3
    assert topic.qualification.projects_complete
    assert topic.representative_units == [result.units[i].ref for i in [0, 1, 3]]
    assert merged.members(topic.id).members[0].ref == result.units[0].ref
    assert merged.members(topic.id).members[0].first_message_id == "message-0"
    assert merged.coverage.unclassified_units == 0
    assert merged.other_summary().qualified_units == 4
    assert merged.other_summary().other_units == 0
    assert merged.unclassified == []
    assert merged.units == result.units
    assert merged.provenance.sources == result.provenance.sources
    assert merged.provenance.input_fingerprint == "canonical-fingerprint"
    assert merged.run_id == merged.provenance.run_id != result.run_id
    assert merged.provenance.topic_merges[0].parent_run_id == result.run_id
    assert merged.provenance.topic_merges[0].topic_ids == ["a", "b"]
    assert merged.provenance.topic_merges[0].score_aggregation == "sum"
    assert merged.provenance.request == result.provenance.request
    assert result.model_dump_json() == before
    assert [row[1] for row in merged.charts["summary"].rows] == ["Installation", "c"]
    restored = TopicResult.model_validate_json(merged.model_dump_json())
    assert restored.other_summary() == merged.other_summary()
    assert restored.provenance.topic_merges == merged.provenance.topic_merges
    for row in zip(*merged.topic_weights.values(), strict=True):
        assert math.fsum(row) == pytest.approx(1)
    # Changes to any returned nested record cannot mutate the source result.
    merged.units[0].ref.chat_id = "changed"
    assert result.model_dump_json() == before


def test_merge_terms_retain_missing_vocabulary_mass_and_report_basis(result):
    merged = result.merge(["a", "b"], label="Combined")
    topic = merged.topics[0]
    assert topic.terms == [
        TopicTerm(term="a", weight=0.25),
        TopicTerm(term="b", weight=0.25),
    ]
    assert sum(term.weight for term in topic.terms) == 0.5
    assert topic.term_basis == "merged_stored_terms"
    assert any(
        "stored terms" in warning for warning in merged.wordcloud(topic.id).warnings
    )
    assert (
        merged.provenance.topic_merges[0].term_aggregation
        == "support_weighted_stored_terms"
    )
    result.topics[0].terms = []
    partial = result.merge(["a", "b"], label="Partial terms")
    assert partial.topics[0].terms == [TopicTerm(term="b", weight=0.25)]


def test_merge_applies_keyword_diversity_without_changing_weights(result):
    result.topics[0].terms = [
        TopicTerm(term="database", weight=0.4),
        TopicTerm(term="database migration", weight=0.3),
    ]
    result.topics[1].terms = [TopicTerm(term="authentication", weight=0.2)]
    ordinary = result.merge(["a", "b"], label="Combined")
    result.provenance.request.controls.keyword_diversity = 0.6
    diverse = result.merge(["a", "b"], label="Combined")
    assert ordinary.topics[0].keywords == [
        "database",
        "database migration",
        "authentication",
    ]
    assert diverse.topics[0].keywords == [
        "database",
        "authentication",
        "database migration",
    ]
    assert {term.term: term.weight for term in ordinary.topics[0].terms} == {
        term.term: term.weight for term in diverse.topics[0].terms
    }
    assert diverse.topic_weights == ordinary.topic_weights


def test_multiple_merges_record_lineage_and_derive_run_bound_cursors(result):
    first = result.merge(["a", "b"], label="First")
    second = first.merge([first.topics[0].id, "c"], label="Everything")
    assert len(second.provenance.topic_merges) == 2
    assert second.provenance.topic_merges[-1].parent_run_id == first.run_id
    assert second.topic_weights[second.topics[0].id] == pytest.approx([1, 1, 1, 1])
    assert second.run_id != first.run_id
    assert result.merge(["b", "a"], label="First").run_id == first.run_id
    cursor = first.members(first.topics[0].id, limit=1).next_cursor
    with pytest.raises(AnalyticsError, match="another result"):
        second.members(second.topics[0].id, cursor=cursor)


def test_supplied_categories_use_maximum_and_count_union(result):
    result.score_kind = "cosine_similarity"
    result.topic_weights = {
        "a": [0.9, 0.4, -0.5, 0.1],
        "b": [0.8, 0.5, -0.2, 0.2],
        "c": [0.7, 0.8, 0.9, 0.1],
    }
    merged = result.merge(["a", "b"], label="Category union")
    topic = merged.topics[0]
    assert merged.topic_weights[topic.id] == [0.9, 0.5, -0.2, 0.2]
    assert topic.weighted_units is None
    assert topic.matched_units == 2
    assert merged.provenance.topic_merges[0].score_aggregation == "maximum"
    assert merged.other_summary().unassigned_units == 1


def test_assignment_merges_keep_density_noise_unassigned(result):
    result.score_kind = "assignment"
    result.topic_weights = {"a": [1, 0, 0, 0], "b": [0, 1, 0, 0], "c": [0, 0, 1, 0]}
    merged = result.merge(["a", "b"], label="Group")
    topic = merged.topics[0]
    assert merged.topic_weights[topic.id] == [1, 1, 0, 0]
    assert topic.matched_units == 2
    assert topic.weighted_units is None
    assert merged.other_summary().unassigned_units == 1


def test_other_is_disjoint_and_has_bounded_evidence(result):
    result.topic_weights["c"][3] = 0.3
    # Recompute qualification so all three topics fail the two-chat threshold.
    for topic in result.topics:
        topic.qualification = qualify(
            result.units, result.topic_weights[topic.id], result.provenance.request
        )
    summary = result.other_summary()
    assert isinstance(summary, TopicOtherSummary)
    assert summary.modelled_units == summary.other_units == 4
    assert summary.below_support_units == 3
    assert summary.unassigned_units == 1
    assert summary.qualified_units == 0
    assert summary.unaccounted_units == 0
    page = result.other_members(limit=2)
    assert len(page.members) == 2 and page.next_cursor is not None
    rest = result.other_members(limit=2, cursor=page.next_cursor)
    assert [member.ref for member in [*page.members, *rest.members]] == [
        member.ref for member in result.units
    ]
    assert rest.next_cursor is None
    with pytest.raises(AnalyticsError, match="another result"):
        result.other_members(reason="unassigned", cursor=page.next_cursor)
    with pytest.raises(AnalyticsError, match="1 through 1000"):
        result.other_members(limit=1001)
    with pytest.raises(AnalyticsError, match="supported Other reason"):
        result.other_members(reason="bad")


def test_focus_and_filter_counts_are_separate_from_modelled_other(result):
    focus = result.units[0].model_copy(deep=True)
    focus.ref.chat_id = "focus-excluded"
    result.focus_excluded = [ScoredMember(member=focus, similarity=0.1)]
    result.coverage.focus_excluded_units = 1
    result.coverage.empty_units = 2
    result.coverage.subagent_excluded_units = 3
    result.coverage.cleaned_empty_units = 4
    result.coverage.sampled_out_units = 5
    result.coverage.unusable_units = 6
    result.coverage.selected_units = 25
    summary = result.other_summary()
    assert summary.modelled_units == 4
    assert summary.other_units == 2
    assert summary.focus_excluded_units == 1
    assert sum(summary.filtering.model_dump().values()) == 20
    assert summary.unaccounted_units == 0
    assert len(result.other_members().members) == 2
    assert result.other_members(reason="focus_excluded").members == [focus]
    result.focus_excluded = []
    assert "no stored member references" in result.other_summary().warnings[0]


def test_acknowledgement_exclusions_are_counted_and_paged_separately(result):
    excluded = result.units[0].model_copy(deep=True)
    excluded.ref.chat_id = "acknowledgement"
    result.acknowledgement_excluded = [excluded]
    result.coverage.acknowledgement_excluded_units = 1
    result.coverage.selected_units += 1
    summary = result.other_summary()
    assert summary.other_units == 2
    assert summary.filtering.acknowledgement_excluded_units == 1
    assert summary.unaccounted_units == 0
    assert result.other_members(reason="acknowledgement_excluded").members == [excluded]
    merged = result.merge(["a", "b"], label="Combined")
    assert merged.acknowledgement_excluded == [excluded]
    assert merged.other_summary().filtering.acknowledgement_excluded_units == 1
    result.acknowledgement_excluded = []
    assert "no stored member references" in result.other_summary().warnings[0]


def test_minimum_units_qualifies_turn_topics_within_one_chat(result):
    result.unit = "turn"
    for index, member in enumerate(result.units):
        member.ref.chat_id = "one-chat"
        member.ref.source_id = "laptop"
        member.ref.turn_id = f"turn-{index}"
    result.provenance.request.controls.qualification = TopicQualification(
        min_chats=1, min_units=3, min_weight=0.4
    )
    for topic in result.topics:
        topic.qualification = qualify(
            result.units, result.topic_weights[topic.id], result.provenance.request
        )
        assert topic.qualification.reasons == ["min_units"]
    merged = result.merge(["a", "b"], label="Within a chat")
    assert merged.topics[0].qualification.status == "qualified"
    assert merged.topics[0].qualification.chats == 1
    assert merged.topics[0].qualification.units == 3
    assert merged.other_summary().qualified_units == 3
    assert merged.other_summary().below_support_units == 1


def test_member_metadata_and_context_survive_fit_and_merge(dataset):
    from category_fixture import batch, controls

    from mash.insights.analysis.selection import prepare
    from mash.insights.analysis.semantic import member
    from mash.insights.analysis.topic_fit import topics

    dataset.messages[0].content = "apple orchard orchard banana citrus"
    options = AnalysisOptions(action="topics", controls=controls())
    prepared = prepare(dataset, options)
    context_ref = UnitRef(source_id="laptop", chat_id="same-chat", turn_id="context")
    prepared.units[0].context_refs = [context_ref]
    evidence = member(prepared.units[0])
    assert evidence.project == "mash" and evidence.project_known
    assert evidence.context_refs == [context_ref]
    # Actual supplied categories preserve metadata through the public result.
    fitted = topics(prepared, options, batch(prepared))
    assert fitted.units[0].context_refs == [context_ref]
    assert fitted.units[0].project == "mash"


def test_legacy_projects_are_explicit_and_required_project_support_refuses_merge(
    result,
):
    payload = result.model_dump(mode="json")
    for member in payload["units"]:
        del member["project"]
        del member["project_known"]
    legacy = TopicResult.model_validate(payload)
    merged = legacy.merge(["a", "b"], label="Legacy")
    assert merged.topics[0].qualification is not None
    assert merged.topics[0].qualification.projects == 0
    assert not merged.topics[0].qualification.projects_complete
    assert any("lower bound" in warning for warning in merged.warnings)
    legacy.provenance.request.controls.qualification.min_projects = 1
    with pytest.raises(AnalyticsError, match="project evidence"):
        legacy.merge(["a", "b"], label="Unsupported")


@pytest.mark.parametrize("ids", [[], ["a"], ["a", "a"], ["a", "missing"], "ab"])
def test_invalid_merge_selection(result, ids):
    with pytest.raises(AnalyticsError):
        result.merge(ids, label="Merged")


@pytest.mark.parametrize("label", ["", "  ", "x" * 201])
def test_invalid_merge_label(result, label):
    with pytest.raises(AnalyticsError):
        result.merge(["a", "b"], label=label)


@pytest.mark.parametrize("weights", [[1.0], [math.nan, 0, 0, 0], [0.9, 0.9, 0.9, 0.9]])
def test_merge_rejects_inconsistent_weight_arrays(result, weights):
    result.topic_weights["a"] = weights
    with pytest.raises(AnalyticsError):
        result.merge(["a", "b"], label="Invalid")
