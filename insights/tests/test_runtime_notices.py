"""Runtime cleanup is explicit, bounded by markup, and leaves canonical text intact."""

import pytest
from category_fixture import batch, controls
from pydantic import ValidationError
from test_analysis import corpus as corpus

from mash import insights
from mash.insights.analysis.models import AnalysisOptions, PreparationChanges
from mash.insights.analysis.runtime_notices import remove_runtime_notices
from mash.insights.analysis.selection import prepare
from mash.insights.reports import Definition, ReportStore, refresh_report

NOTICE = "<side-sessions-event>Session status changed.</side-sessions-event>"


@pytest.mark.parametrize(
    ("content", "expected", "count"),
    [
        (NOTICE, "", 1),
        (f"before\n{NOTICE}\nafter", "before\n\nafter", 1),
        (f"  {NOTICE}\r\n{NOTICE}", "\r\n", 2),
        ("<side-sessions-event>\nComplete notice\n</side-sessions-event>\n", "\n", 1),
        ("[Request interrupted by user]", "", 1),
        ("Fix it\n[Request interrupted by user for tool use]\n", "Fix it\n\n", 1),
    ],
)
def test_complete_standalone_notices(content, expected, count):
    assert remove_runtime_notices(content) == (expected, count)


@pytest.mark.parametrize(
    "content",
    [
        f"Example {NOTICE}",
        "Show [Request interrupted by user] in the log",
        "```\n[Request interrupted by user]\n```",
        f"{NOTICE} is the format",
        f"> {NOTICE}",
        f"    {NOTICE}",
        f"\t{NOTICE}",
        f'"{NOTICE}"',
        f"`{NOTICE}`",
        f"```xml\n{NOTICE}\n```",
        f"~~~~\n{NOTICE}\n~~~\n{NOTICE}\n~~~~",
        f"```\n{NOTICE}",
        "<side-sessions-event>incomplete",
        f"<side-sessions-event>\n{NOTICE}\n</side-sessions-event>",
        f"<side-sessions-event>\n```xml\n{NOTICE}\n```",
        f"<side-sessions-event>\n{NOTICE}",
        f"<side-sessions-event>\n{NOTICE}\n{NOTICE}",
        "<side-sessions-event type='status'>notice</side-sessions-event>",
        "<Side-Sessions-Event>notice</Side-Sessions-Event>",
    ],
)
def test_quotes_code_and_malformed_blocks_are_preserved(content):
    assert remove_runtime_notices(content) == (content, 0)


def test_cleanup_after_closed_fence():
    quoted = f"```xml\n{NOTICE}\n```\n"
    assert remove_runtime_notices(quoted + NOTICE) == (quoted, 1)


def test_normal_preparation_default_compatibility_and_empty_units(corpus):
    original = corpus.messages[0].content
    corpus.messages[0].content = f"{NOTICE}\n{original}"
    corpus.messages[1].content = NOTICE
    before = corpus.model_dump_json()
    default = prepare(corpus, AnalysisOptions(action="preview"))
    explicit = prepare(
        corpus,
        AnalysisOptions(
            action="preview",
            controls=insights.AnalysisControls(exclude_runtime_notices=False),
        ),
    )
    assert default == explicit
    assert default.preparation_changes.runtime_notices == 0
    cleaned = prepare(
        corpus,
        AnalysisOptions(
            action="preview",
            controls=insights.AnalysisControls(exclude_runtime_notices=True),
        ),
    )
    assert cleaned.preparation_changes.runtime_notices == 2
    assert cleaned.preparation_changes.affected_units == 2
    assert cleaned.coverage.cleaned_empty_units == 1
    assert cleaned.units[0].first_message_id == "0"
    assert cleaned.units[0].content.strip() == original
    assert cleaned.units[0].fingerprint != default.units[0].fingerprint
    assert corpus.model_dump_json() == before


def test_saved_refresh_retains_cleanup_and_counts(
    corpus, tmp_path, analysis_session, monkeypatch
):
    monkeypatch.setattr(
        "mash.insights.analysis.runtime.embed",
        lambda prepared, **kwargs: batch(prepared),
    )
    corpus.messages[0].content += "\n" + NOTICE
    options = AnalysisOptions(
        action="topics",
        topic_count=3,
        controls=controls().model_copy(update={"exclude_runtime_notices": True}),
    )
    store = ReportStore(tmp_path)
    report = store.save(Definition(name="Clean themes", analysis=options))
    with analysis_session(dataset=corpus) as session:
        refreshed = refresh_report(store, report, session)
    assert isinstance(refreshed.result, insights.TopicResult)
    assert refreshed.result.preparation_changes.runtime_notices == 1
    saved = store.get(report.id).definition.analysis
    assert saved is not None and saved.controls.exclude_runtime_notices


@pytest.mark.parametrize("first", ["<side-sessions-event>unfinished", "```xml"])
def test_markup_cannot_cross_canonical_message_boundaries(corpus, first):
    corpus.messages[0].content = first
    corpus.messages.append(
        corpus.messages[0].model_copy(
            update={
                "id": "later",
                "ordinal": 1,
                "content": "Real dialogue\n</side-sessions-event>\n" + NOTICE,
            }
        )
    )
    prepared = prepare(
        corpus,
        AnalysisOptions(
            action="preview",
            controls=insights.AnalysisControls(exclude_runtime_notices=True),
        ),
    )
    assert (
        prepared.units[0].content == first + "\nReal dialogue\n</side-sessions-event>\n"
    )
    assert prepared.preparation_changes.runtime_notices == 1
    assert prepared.preparation_changes.affected_units == 1


@pytest.mark.parametrize("value", [-1, 2**64, 0.5, True, "1", None])
def test_runtime_counter_is_nonnegative_integer(value):
    with pytest.raises(ValidationError):
        PreparationChanges.model_validate({"runtime_notices": value})


def test_legacy_defaults_and_control_type():
    assert PreparationChanges.model_validate({}).runtime_notices == 0
    assert not insights.AnalysisControls.model_validate({}).exclude_runtime_notices
    with pytest.raises(ValidationError):
        insights.AnalysisControls.model_validate({"exclude_runtime_notices": "true"})
