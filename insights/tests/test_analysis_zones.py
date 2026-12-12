"""Theme days and timeline bins counted in the analysis's time zone."""

from datetime import UTC, date, datetime
from zoneinfo import ZoneInfo

import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus
from test_project_timeline import topics as topics

from mash.insights.analysis.days import day_floor_ms, day_start_ms, local_day
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.qualification import qualify
from mash.insights.analysis.selection import prepare

HOUR_MS = 3_600_000
NEW_YORK = ZoneInfo("America/New_York")
KOLKATA = ZoneInfo("Asia/Kolkata")


def instant(text: str) -> int:
    return int(datetime.fromisoformat(text).astimezone(UTC).timestamp() * 1000)


@pytest.mark.parametrize(
    ("day", "hours"),
    [(date(2026, 3, 8), 23), (date(2026, 11, 1), 25), (date(2026, 11, 2), 24)],
)
def test_daylight_saving_days_are_one_day_each(day, hours):
    start = day_start_ms(day, NEW_YORK)
    end = day_start_ms(date.fromordinal(day.toordinal() + 1), NEW_YORK)
    assert end - start == hours * HOUR_MS
    assert local_day(start, NEW_YORK) == day
    assert local_day(end - 1, NEW_YORK) == day
    assert day_floor_ms(end - 1, NEW_YORK) == start


def test_half_hour_zone_days_begin_at_their_own_midnight():
    # 19:00 UTC is 00:30 the next morning in India (UTC+05:30).
    late = instant("2026-03-10T19:00:00+00:00")
    assert local_day(late, KOLKATA) == date(2026, 3, 11)
    assert day_floor_ms(late, KOLKATA) == instant("2026-03-11T00:00:00+05:30")
    assert day_floor_ms(late, ZoneInfo("UTC")) == instant("2026-03-10T00:00:00Z")


def test_prepared_days_and_theme_support_count_home_days(corpus):
    # Two messages a few hours apart that straddle UTC midnight but share an
    # evening in New York: two UTC days, one New York day.
    corpus.messages[0].created_at = instant("2026-11-01T18:00:00-05:00")
    corpus.messages[1].created_at = instant("2026-11-01T21:00:00-05:00")
    for zone, days in ((None, 2), ("America/New_York", 1)):
        options = AnalysisOptions(action="prepare", time_zone=zone)
        units = prepare(corpus, options).units[:2]
        assert qualify(units, [1.0, 1.0], options).days == days
    units = prepare(
        corpus, AnalysisOptions(action="prepare", time_zone="America/New_York")
    ).units
    assert units[0].timestamps == [instant("2026-11-01T00:00:00-04:00")]


def test_unknown_zones_are_refused():
    with pytest.raises(ValidationError, match="IANA"):
        AnalysisOptions(action="topics", time_zone="Mars/Base")
    assert AnalysisOptions(action="topics").zone == ZoneInfo("UTC")


def test_timeline_bins_gaps_and_bands_use_the_request_zone(topics):
    # Sunday 1 November 22:00 in New York is Monday 2 November in UTC.
    evening = instant("2026-11-01T22:00:00-05:00")
    topics.units = topics.units[:1]
    topics.topic_weights = {"a": [1], "b": [0]}
    topics.units[0].timestamps = [day_floor_ms(evening, ZoneInfo("UTC"))]
    utc = topics.project_timeline(interval="week")
    assert [(item.period, item.end) for item in utc.activity] == [
        ("2026-11-02", "2026-11-09")
    ]
    assert "calendar bins in UTC" in " ".join(utc.warnings)

    topics.provenance.request.time_zone = "America/New_York"
    topics.units[0].timestamps = [day_floor_ms(evening, NEW_YORK)]
    local = topics.project_timeline(interval="week")
    assert [(item.period, item.end) for item in local.activity] == [
        ("2026-10-26", "2026-11-02")
    ]
    assert "calendar bins in America/New_York time" in " ".join(local.warnings)
    # The drawn band stops after the last day with dialogue, that Sunday.
    assert [tuple(row[4:6]) for row in local.table().rows] == [
        ("2026-10-26", "2026-11-02")
    ]
    by_day = topics.project_timeline(interval="day")
    assert [item.period for item in by_day.activity] == ["2026-11-01"]
    assert [tuple(row[4:6]) for row in by_day.table().rows] == [
        ("2026-11-01", "2026-11-02")
    ]
    chart = topics.timeline(interval="day")
    assert {row[0] for row in chart.rows} == {"2026-11-01"}


def test_timeline_gaps_join_bins_in_a_half_hour_zone(topics):
    topics.units = topics.units[:1]
    topics.topic_weights = {"a": [1], "b": [0]}
    topics.provenance.request.time_zone = "Asia/Kolkata"
    topics.units[0].timestamps = [
        day_floor_ms(instant(text), KOLKATA)
        for text in ("2026-03-10T19:00:00Z", "2026-03-13T18:00:00Z")
    ]
    timeline = topics.project_timeline(interval="day")
    assert [item.period for item in timeline.activity] == ["2026-03-11", "2026-03-13"]
    assert [(gap.start, gap.end) for gap in timeline.gaps] == [
        ("2026-03-12", "2026-03-13")
    ]
