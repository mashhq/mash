"""One canonical history selection and calendar period for a whole report."""

from __future__ import annotations

from datetime import date, datetime, time, timedelta
from typing import Annotated, Literal
from zoneinfo import ZoneInfo

from pydantic import Field, field_validator, model_validator

from ..models import QueryScope, Record
from ..reflection.models import Period

Identifiers = Annotated[list[str], Field(min_length=1, max_length=1000)]


class Scope(Record):
    nodes: Identifiers | None = None
    projects: Identifiers | None = None
    agents: Identifiers | None = None
    exporters: Identifiers | None = None
    sources: Identifiers | None = None
    exclude_subagents: bool = True
    # Chats under any of these topics (topic ids, at any level).
    topics: Identifiers | None = None
    # Chats whose choices name any of these subjects (subject ids).
    subjects: Identifiers | None = None

    @field_validator(
        "nodes", "projects", "agents", "exporters", "sources", "topics", "subjects"
    )
    @classmethod
    def canonical(cls, values: list[str] | None) -> list[str] | None:
        if values is None:
            return None
        if any(not value.strip() for value in values):
            raise ValueError("A scope identifier cannot be blank.")
        return sorted(set(values))

    def selection(self, period: Period) -> QueryScope:
        start, end = period.bounds_ms()
        return QueryScope(
            start=start,
            end=end,
            projects=self.projects,
            agents=self.agents,
            exporters=self.exporters,
            sources=self.sources,
            exclude_subagents=self.exclude_subagents,
            topics=self.topics,
            subjects=self.subjects,
        )


class CalendarMonth(Record):
    """A named month, or an offset from the current local calendar month."""

    mode: Literal["month"] = "month"
    month: date | None = None
    offset: Annotated[int, Field(ge=-1200, le=0)] = -1

    @model_validator(mode="after")
    def first_day(self) -> CalendarMonth:
        if self.month is not None and self.month.day != 1:
            raise ValueError("A calendar month is named by its first day.")
        return self


class FixedRange(Record):
    """Calendar dates, with the displayed final day included."""

    mode: Literal["fixed"] = "fixed"
    start: date
    through: date

    @model_validator(mode="after")
    def ordered(self) -> FixedRange:
        if not 0 <= (self.through - self.start).days < 366:
            raise ValueError("Choose between one and 366 calendar days.")
        return self


class RollingRange(Record):
    mode: Literal["rolling"] = "rolling"
    days: Annotated[int, Field(ge=1, le=366)] = 7


DateRange = Annotated[
    CalendarMonth | FixedRange | RollingRange, Field(discriminator="mode")
]


def resolve(period: DateRange, time_zone: str, now: datetime) -> Period:
    """Resolve once per run; each section receives these same exact instants."""
    if now.utcoffset() is None:
        raise ValueError("Resolving a report period needs an aware current time.")
    zone = ZoneInfo(time_zone)
    today = now.astimezone(zone).date()
    if isinstance(period, CalendarMonth):
        if period.month is not None:
            start = period.month
        else:
            index = today.year * 12 + today.month - 1 + period.offset
            start = date(index // 12, index % 12 + 1, 1)
        end = (start.replace(day=28) + timedelta(days=4)).replace(day=1)
    elif isinstance(period, FixedRange):
        start = period.start
        end = period.through + timedelta(days=1)
    else:
        start = today - timedelta(days=period.days - 1)
        end = today + timedelta(days=1)
    return Period(
        start=datetime.combine(start, time.min, zone).isoformat(),
        end=datetime.combine(end, time.min, zone).isoformat(),
        time_zone=time_zone,
    )
