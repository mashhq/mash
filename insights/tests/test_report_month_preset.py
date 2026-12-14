from datetime import date

import orjson
import pytest
from pydantic import ValidationError

from mash.insights.reports.document_models import Definition, MonthPreset
from mash.insights.reports.document_scope import CalendarMonth
from mash.insights.reports.document_service import (
    DocumentRequest,
    PrepareMonth,
    execute,
)


def prepare(directory, month="2026-11-01", zone="America/New_York"):
    return execute(
        DocumentRequest(
            operation="document",
            request=PrepareMonth(
                action="month",
                preset=MonthPreset.model_validate_json(
                    orjson.dumps({"month": month, "time_zone": zone})
                ),
            ),
        ),
        directory,
    ).prepared


def test_month_preset_is_a_stable_read_only_definition_with_calendar_bounds(tmp_path):
    first = prepare(tmp_path)
    assert first is not None
    assert prepare(tmp_path) == first
    assert not list(tmp_path.iterdir())
    assert first.preset == MonthPreset(
        month=date(2026, 11, 1), time_zone="America/New_York"
    )
    assert first.report.definition.name == "Your month"
    assert len(first.report.definition.sections) == 14
    assert first.period.start == "2026-11-01T00:00:00-04:00"
    assert first.period.end == "2026-12-01T00:00:00-05:00"
    same_scope = Definition(
        name="My report",
        time_zone="America/New_York",
        period=CalendarMonth(month=date(2026, 11, 1)),
    )
    assert first.scope_key == same_scope.scope_key(first.period)
    other_month = prepare(tmp_path, month="2026-10-01")
    other_zone = prepare(tmp_path, zone="UTC")
    assert other_month is not None and other_zone is not None
    assert len({first.report.id, other_month.report.id, other_zone.report.id}) == 3
    assert len({first.scope_key, other_month.scope_key, other_zone.scope_key}) == 3


@pytest.mark.parametrize(
    ("month", "zone"),
    [("2026-11-02", "UTC"), ("2026-13-01", "UTC"), ("2026-11-01", "Not/AZone")],
)
def test_month_preset_rejects_non_calendar_or_unknown_zone_input(tmp_path, month, zone):
    with pytest.raises(ValidationError):
        prepare(tmp_path, month, zone)
    assert not list(tmp_path.iterdir())
