"""A reflection period is named by its instants and its zone's offsets."""

import pytest

from mash.insights.reflection.models import Period


def month(start: str, end: str, zone: str) -> Period:
    return Period(start=start, end=end, time_zone=zone)


NOVEMBER_SAIGON = ("2026-11-01T00:00:00+07:00", "2026-12-01T00:00:00+07:00")
NOVEMBER_CET = ("2026-11-01T00:00:00+01:00", "2026-12-01T00:00:00+01:00")
NOVEMBER_UTC = ("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z")


@pytest.mark.parametrize(
    ("bounds", "zone", "alias"),
    [
        # Link names for one zone.
        (NOVEMBER_SAIGON, "Asia/Saigon", "Asia/Ho_Chi_Minh"),
        # Two zones with one clock all month.
        (NOVEMBER_CET, "Europe/Berlin", "Europe/Paris"),
        # London and Lisbon have kept the same clock since 1996.
        (NOVEMBER_UTC, "Europe/London", "Europe/Lisbon"),
    ],
)
def test_zones_with_the_same_offsets_name_one_period(bounds, zone, alias):
    assert month(*bounds, zone).same_as(month(*bounds, alias))
    assert month(*bounds, zone).identity() == month(*bounds, alias).identity()


def test_zones_whose_offsets_once_differed_name_different_periods():
    # Lisbon kept Central European Time from 1992 to 1996.
    bounds = ("1993-11-01T00:00:00Z", "1993-12-01T00:00:00Z")
    assert not month(*bounds, "Europe/London").same_as(month(*bounds, "Europe/Lisbon"))


def test_a_clock_change_in_one_zone_only_names_a_different_period():
    # Berlin moves to summer time on 29 March 2026; Lagos stays at +01:00.
    march = ("2026-03-01T00:00:00+01:00", "2026-04-01T00:00:00+02:00")
    assert not month(*march, "Europe/Berlin").same_as(month(*march, "Africa/Lagos"))
    # In January both keep +01:00 all month.
    january = ("2026-01-01T00:00:00+01:00", "2026-02-01T00:00:00+01:00")
    assert month(*january, "Europe/Berlin").same_as(month(*january, "Africa/Lagos"))


def test_different_offsets_or_instants_name_different_periods():
    assert not month(*NOVEMBER_UTC, "UTC").same_as(month(*NOVEMBER_UTC, "Asia/Saigon"))
    later = ("2026-11-01T00:00:00Z", "2026-12-01T01:00:00Z")
    assert not month(*NOVEMBER_UTC, "UTC").same_as(month(*later, "UTC"))


def test_the_offsets_are_runs_by_hour():
    march = month(
        "2026-03-01T00:00:00+01:00", "2026-04-01T00:00:00+02:00", "Europe/Berlin"
    )
    # 29 March 01:00 UTC is 28 days and 2 hours after 28 February 23:00 UTC.
    assert march.identity()[2] == "3600@0;7200@674"
    year = month("2026-01-01T00:00:00Z", "2027-01-01T00:00:00Z", "UTC")
    assert year.identity()[2] == "0@0"
