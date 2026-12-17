from datetime import UTC, date, datetime

import pytest
from pydantic import ValidationError

from mash.insights.reflection.models import Period
from mash.insights.reports.document_models import (
    BuiltinSection,
    Definition,
    QuestionSection,
)
from mash.insights.reports.document_scope import (
    CalendarMonth,
    FixedRange,
    RollingRange,
    Scope,
    resolve,
)


def test_question_discards_retired_plan_but_keeps_scope_and_wording():
    saved = {
        "type": "question",
        "id": "storage",
        "question": "What storage choices did we discuss?",
        "period": "all_history",
        "plan": {"steps": [{"method": "retired"}]},
        "planned_at": "2026-12-01T00:00:00Z",
        "enabled": False,
        "width": "wide",
    }
    section = QuestionSection.model_validate(saved)
    assert section.model_dump() == {
        key: value for key, value in saved.items() if key not in {"plan", "planned_at"}
    }
    assert "plan" in saved  # Reading does not mutate the caller's document.
    with pytest.raises(ValidationError, match="extra_forbidden"):
        QuestionSection.model_validate({**saved, "unexpected": True})


def test_month_uses_local_calendar_and_crosses_dst():
    period = resolve(
        CalendarMonth(), "America/New_York", datetime(2026, 12, 1, 5, tzinfo=UTC)
    )
    assert period.start == "2026-11-01T00:00:00-04:00"
    assert period.end == "2026-12-01T00:00:00-05:00"
    # One minute earlier is still November in the report's home zone.
    earlier = resolve(
        CalendarMonth(), "America/New_York", datetime(2026, 12, 1, 4, 59, tzinfo=UTC)
    )
    assert earlier.start == "2026-10-01T00:00:00-04:00"


def test_fixed_and_rolling_ranges_include_the_displayed_final_day():
    now = datetime(2026, 3, 10, 12, tzinfo=UTC)
    fixed = resolve(
        FixedRange(start=date(2026, 3, 4), through=date(2026, 3, 10)),
        "America/New_York",
        now,
    )
    rolling = resolve(RollingRange(days=7), "America/New_York", now)
    assert fixed == rolling
    assert fixed.start == "2026-03-04T00:00:00-05:00"
    assert fixed.end == "2026-03-11T00:00:00-04:00"


def test_scope_is_canonical_but_never_turns_empty_selection_into_all():
    scope = Scope(projects=["b", "a", "a"], exporters=["hermes-engineer"])
    assert scope.projects == ["a", "b"]
    period = resolve(CalendarMonth(), "UTC", datetime(2026, 12, 14, tzinfo=UTC))
    selection = scope.selection(period)
    assert selection.projects == ["a", "b"]
    assert selection.exporters == ["hermes-engineer"]
    assert selection.exclude_subagents
    assert (selection.start, selection.end) == period.bounds_ms()
    with pytest.raises(ValidationError):
        Scope(projects=[])
    with pytest.raises(ValidationError):
        Scope(nodes=[" "])


def test_layout_and_title_do_not_change_history_identity():
    report = Definition(name="Your month", time_zone="UTC")
    period = resolve(
        report.period, report.time_zone, datetime(2026, 12, 14, tzinfo=UTC)
    )
    original = report.scope_key(period)
    edited = Definition(
        name="My retrospective",
        time_zone="UTC",
        sections=[
            BuiltinSection(id="activity", kind="activity", width="wide"),
            BuiltinSection(id="summary", kind="summary"),
        ],
    )
    assert edited.scope_key(period) == original
    edited.scope = Scope(projects=["mash"])
    assert edited.scope_key(period) != original
    edited.scope = Scope(exporters=["hermes-engineer"])
    assert edited.scope_key(period) != original


def test_section_identity_and_enabled_content_are_validated():
    summary = BuiltinSection(id="summary", kind="summary")
    with pytest.raises(ValidationError, match="own identifier"):
        Definition(name="Test", time_zone="UTC", sections=[summary, summary])
    with pytest.raises(ValidationError, match="only once"):
        Definition(
            name="Test",
            time_zone="UTC",
            sections=[summary, BuiltinSection(id="other", kind="summary")],
        )
    with pytest.raises(ValidationError, match="at least one"):
        Definition(
            name="Test",
            time_zone="UTC",
            sections=[BuiltinSection(id="summary", kind="summary", enabled=False)],
        )


def test_invalid_dates_time_zone_and_unknown_fields_are_rejected():
    with pytest.raises(ValidationError):
        CalendarMonth(month=date(2026, 12, 14))
    with pytest.raises(ValidationError):
        FixedRange(start=date(2026, 1, 2), through=date(2026, 1, 1))
    with pytest.raises(ValidationError):
        RollingRange(days=367)
    with pytest.raises(ValidationError):
        Definition(name="Test", time_zone="not/a/zone")
    with pytest.raises(ValueError, match="aware"):
        resolve(CalendarMonth(), "UTC", datetime(2026, 12, 14))
    with pytest.raises(ValidationError):
        Definition.model_validate_json(
            '{"name":"Test","time_zone":"UTC","unscoped":true}'
        )


def test_all_history_is_a_question_choice_not_a_report_or_reflection_period():
    question = QuestionSection(id="ever", question="Did we ever discuss storage?")
    assert question.period == "report"
    question.period = "all_history"
    report = Definition(name="Review", time_zone="UTC", sections=[question])
    restored = Definition.model_validate_json(report.model_dump_json())
    assert restored.sections == [question]
    assert restored.period == CalendarMonth()
    with pytest.raises(ValidationError):
        Definition.model_validate(
            {"name": "Review", "time_zone": "UTC", "period": {"mode": "all_history"}}
        )
    with pytest.raises(ValidationError):
        Period(
            start="2020-01-01T00:00:00Z", end="2026-01-01T00:00:00Z", time_zone="UTC"
        )
