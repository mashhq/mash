"""A section can stand alone without relaxing its evidence contract."""

import pytest
from pydantic import TypeAdapter, ValidationError
from test_reflection import PERIOD, november, writeup
from test_reflection_sections import changed, project_month, tendency

from mash.insights.errors import AnalyticsError
from mash.insights.reflection import context, history
from mash.insights.reports.section_drafts import (
    Draft,
    Observations,
    Priorities,
    Projects,
    Provenance,
    Summary,
    Topics,
    checked,
)


def validate(draft, built=None):
    source = history.read((built or november()).dataset(), PERIOD)
    metadata = Provenance.model_validate(
        writeup().model_dump(include=set(Provenance.model_fields))
    )
    return checked(draft, metadata, source, context.build(source, []))


def test_summary_does_not_require_other_sections():
    draft = Summary(kind="summary", headline="A quieter month", summary="You focused.")
    assert validate(draft) == draft


def test_section_cannot_smuggle_another_section_or_metadata():
    adapter = TypeAdapter(Draft)
    for extra in ({"topics": []}, {"source_revision": "invented"}):
        with pytest.raises(ValidationError):
            adapter.validate_python(
                {"kind": "summary", "headline": "Hello", "summary": "World", **extra}
            )


def test_observation_still_rejects_a_foreign_message():
    observation = writeup().observations[0].model_copy(deep=True)
    observation.evidence[0].chat_id = "outside-scope"
    with pytest.raises(AnalyticsError, match=r"observations\[0\].evidence"):
        validate(Observations(kind="observations", observations=[observation]))


def test_project_habits_still_reject_another_projects_evidence():
    draft = Projects.model_validate(
        {
            "kind": "projects",
            "projects": [
                {
                    "repository": "shop",
                    "tendencies": [tendency("billing", "billing-m0", "billing")],
                }
            ],
        }
    )
    with pytest.raises(AnalyticsError, match="not from a chat in shop"):
        validate(draft, project_month())


def test_topic_shares_are_measured_for_an_independent_section():
    topics = writeup().topics
    for topic in topics:
        topic.share = 0.99
    result = validate(Topics(kind="topics", topics=topics))
    assert result.topics[0].share == 0.5


def test_priorities_count_projects_without_generating_project_habits():
    built = project_month()
    result = validate(Priorities(kind="priorities", areas=changed(built).areas), built)
    assert result.areas[0].projects[0].name == "shop"
    assert result.areas[0].projects[0].share == 1.0


def test_invalid_icon_is_rejected_without_other_sections():
    observation = writeup().observations[0].model_copy(update={"icon": "invented"})
    with pytest.raises(AnalyticsError, match="not a topic icon"):
        validate(Observations(kind="observations", observations=[observation]))


@pytest.mark.parametrize(
    "field,value",
    [
        ("source_revision", "another-revision"),
        ("generated_by", {"via": "agent", "agent": "external"}),
    ],
)
def test_section_provenance_must_match_mash_and_its_history(field, value):
    source = history.read(november().dataset(), PERIOD)
    metadata = Provenance.model_validate(
        {
            **writeup().model_dump(include=set(Provenance.model_fields)),
            field: value,
        }
    )
    with pytest.raises(AnalyticsError):
        checked(
            Summary(kind="summary", headline="Hello", summary="World"),
            metadata,
            source,
            context.build(source, []),
        )
