"""Acknowledgement cleanup preserves selections, context identities and counts."""

from datetime import UTC, datetime

import pytest
from pydantic import ValidationError

from mash import insights
from mash.insights.analysis.acknowledgements import is_acknowledgement
from mash.insights.analysis.models import AnalysisOptions, AnalysisRequest
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.worker import execute
from mash.insights.models import Message, Turn


@pytest.mark.parametrize(
    "text",
    [
        "okok",
        "YES!",
        "yeah, yes",
        "thank you",
        "okay…",
        "Sure!",
        "ok, sounds good",
        "Let's do it",
        "go ahead",
        "LGTM",
    ],
)
def test_standalone_acknowledgements(text):
    assert is_acknowledgement(text)


@pytest.mark.parametrize(
    "text",
    [
        "yes, use PostgreSQL",
        "Use Rust",
        "no",
        "okay deployment failed",
        "sounds good, but use Rust",
        "go",
        "good",
        "",
        "...",
        "`yes`",
        "> yes",
        "yes()",
        '"yes"',
        "```\nyes\n```",
    ],
)
def test_substantive_text_and_quoted_words_are_preserved(text):
    assert not is_acknowledgement(text)


@pytest.fixture
def conversation(dataset):
    texts = ["Design the search index", "okok", "yes", "Use PostgreSQL"]
    dataset.messages = [
        Message(
            source_id="laptop",
            chat_id="same-chat",
            id=f"m{i}",
            turn_id=f"t{i}",
            ordinal=i,
            role="user",
            content=text,
            created_at=1735689600000 + i * 86400000,
        )
        for i, text in enumerate(texts)
    ]
    dataset.turns = [
        Turn(
            source_id="laptop",
            chat_id="same-chat",
            id=f"t{i}",
            boundary="user_reply",
            closed=True,
        )
        for i in range(len(texts))
    ]
    dataset.evidence = []
    return dataset


def options(mode, **kwargs):
    return AnalysisOptions(
        action="prepare",
        unit="turn",
        controls=insights.AnalysisControls(acknowledgement_mode=mode),
        **kwargs,
    )


def test_exclusion_counts_evidence_and_canonical_immutability(conversation):
    before = conversation.model_dump_json()
    result = prepare(conversation, options("exclude"))
    assert [unit.ref.turn_id for unit in result.units] == ["t0", "t3"]
    assert [unit.ref.turn_id for unit in result.acknowledgement_excluded] == [
        "t1",
        "t2",
    ]
    assert all(unit.content == "" for unit in result.acknowledgement_excluded)
    assert result.coverage.selected_units == 4
    assert result.coverage.acknowledgement_excluded_units == 2
    assert result.coverage.cleaned_empty_units == result.coverage.empty_units == 0
    assert result.coverage.selected_messages == 4
    assert result.preparation_changes.acknowledgement_messages == 2
    assert result.preparation_changes.affected_units == 2
    assert conversation.model_dump_json() == before


def test_context_retains_own_evidence_and_uses_one_substantive_selected_turn(
    conversation,
):
    before = conversation.model_dump_json()
    result = prepare(conversation, options("context"))
    assert result.units[1].content == "Design the search index\n\nokok"
    assert result.units[2].content == "Design the search index\n\nyes"
    assert result.units[1].first_message_id == "m1"
    assert result.units[1].ref.turn_id == "t1"
    assert result.units[1].context_refs[0].turn_id == "t0"
    assert result.preparation_changes.contextualized_units == 2
    assert result.preparation_changes.context_unavailable_units == 0
    assert result.coverage.acknowledgement_excluded_units == 0
    assert (
        result.units[1].fingerprint
        != prepare(conversation, options("keep")).units[1].fingerprint
    )
    assert conversation.model_dump_json() == before


def test_context_respects_dates_selected_turns_and_text_budget(conversation):
    selected = insights.AnalysisScope(start=datetime(2025, 1, 2, tzinfo=UTC))
    result = prepare(conversation, options("context", selection=selected))
    assert result.preparation_changes.context_unavailable_units == 2
    assert all(not unit.context_refs for unit in result.units)
    selected = insights.AnalysisScope(
        turns=(
            insights.TurnRef(
                source_id="laptop",
                chat_id="same-chat",
                turn_id="t2",
            ),
        )
    )
    result = prepare(conversation, options("context", selection=selected))
    assert result.units[0].content == "yes"
    conversation.messages[0].content = "index " * 1000
    result = prepare(conversation, options("context"))
    assert len(result.units[1].content) == 4000 + 2 + len("okok")
    with pytest.raises(insights.AnalyticsError, match="exceeds"):
        prepare(
            conversation,
            options("context", limits=insights.AnalysisLimits(max_text_bytes=6500)),
        )


def test_acknowledgements_in_dialogue_and_chat_mode(conversation):
    conversation.messages.append(
        Message(
            source_id="laptop",
            chat_id="same-chat",
            id="answer",
            turn_id="t1",
            ordinal=10,
            role="assistant",
            content="Search needs an inverted index.",
        )
    )
    request = options("exclude", text="dialogue")
    result = prepare(conversation, request)
    assert (
        next(unit for unit in result.units if unit.ref.turn_id == "t1").content
        == "Search needs an inverted index."
    )
    assert result.coverage.acknowledgement_excluded_units == 1
    request = request.model_copy(update={"unit": "chat"})
    result = prepare(conversation, request)
    assert result.coverage.acknowledgement_excluded_units == 0
    assert result.preparation_changes.acknowledgement_messages == 2
    assert "PostgreSQL" in result.units[0].content


def test_preview_and_controls_validation(conversation):
    request = options("exclude").model_copy(update={"action": "preview"})
    result = execute(
        AnalysisRequest(operation="analysis", dataset=conversation, request=request)
    )
    assert result.coverage.acknowledgement_excluded_units == 2
    with pytest.raises(ValidationError, match="turn analysis"):
        AnalysisOptions(
            action="topics",
            controls=insights.AnalysisControls(acknowledgement_mode="context"),
        )
    with pytest.raises(ValidationError):
        insights.AnalysisControls.model_validate({"acknowledgement_mode": "guess"})


def test_context_never_crosses_source_or_chat(conversation):
    conversation.turns[1].source_id = "server"
    conversation.messages[1].source_id = "server"
    result = prepare(conversation, options("context"))
    isolated = next(unit for unit in result.units if unit.ref.source_id == "server")
    assert isolated.content == "okok"
    assert isolated.context_refs == []
    assert result.preparation_changes.context_unavailable_units == 1


def test_keep_mode_matches_legacy_and_context_uses_cleaned_words(conversation):
    legacy = prepare(conversation, AnalysisOptions(action="prepare", unit="turn"))
    assert legacy == prepare(conversation, options("keep"))
    request = options("context")
    request.controls.exclude_terms = ["index", "okok", "yes"]
    result = prepare(conversation, request)
    assert result.units[1].content.strip() == "Design the search"
    assert "index" not in result.units[1].content
    assert result.coverage.cleaned_empty_units == 0
