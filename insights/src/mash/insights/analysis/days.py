"""Calendar days in the zone an analysis counts them in.

A day is a date label; only its first instant is a timestamp, so a day that
lasts 23 or 25 hours across a daylight-saving change is still one day. An
analysis without a zone counts UTC days, as every stored request did before
zones existed.
"""

from datetime import date, datetime, time
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

UTC_ZONE = ZoneInfo("UTC")
DAY_MS = 86_400_000


def known_zone(name: str) -> str:
    """Return an IANA zone name Python can read, or raise ValueError."""
    try:
        ZoneInfo(name)
    except (ValueError, ZoneInfoNotFoundError) as error:
        raise ValueError("Choose a known IANA time zone.") from error
    return name


def local_day(timestamp_ms: int, zone: ZoneInfo) -> date:
    """The day an instant falls on; raises for instants Python cannot represent."""
    return datetime.fromtimestamp(timestamp_ms / 1000, zone).date()


def day_start_ms(day: date, zone: ZoneInfo) -> int:
    """The instant a day begins in a zone, in epoch milliseconds.

    Where a zone skips midnight, Python reads the missing wall time with the
    offset before the change, which names the day's first real instant.
    """
    return round(datetime.combine(day, time.min, zone).timestamp() * 1000)


def day_floor_ms(timestamp_ms: int, zone: ZoneInfo) -> int:
    """The first instant of the day an instant falls on.

    An instant past what Python's calendar represents keeps its UTC day, so
    it still counts once; the timeline later reports it as unusable.
    """
    if zone == UTC_ZONE:
        return timestamp_ms // DAY_MS * DAY_MS
    try:
        return day_start_ms(local_day(timestamp_ms, zone), zone)
    except (ValueError, OverflowError, OSError):
        return timestamp_ms // DAY_MS * DAY_MS
