"""What the period settled: memory saved, replaced and withdrawn in it.

The service reads these rows from its memory views for the period and sends
them with the request (``MemoryRows``): every record first saved in the
period, withdrawn in it, or on either side of a supersession made in it,
each at its current revision with one of its cited messages when its evidence
still holds. ``state`` and ``review`` are how the record reads once the
person's reviews of that revision apply: one withdrawn by review is withdrawn
from the review's time (its ``ended_at``), and one kept is established.
Nothing here reads the service. The facts count records by project and show a
bounded number of them, each citing its record and that message, so the page
can open both.

The rows may also carry the records agents asked Mash for most in the period
(``reads``), which the service counts from its usage log: a record counts
each time an agent or a command recalled, listed or looked it up, not when
Mash's plugin showed it unasked. The facts show the first few as
``leaned_on``. They are a reading of the log as it stood, so they are left
out of the rows' fingerprint and of the records a writeup is kept with: a
month does not go stale because an agent asked for something.

A period the service could not read memory for (a service from before the
memory views, or more rows than the bound) carries no rows, and its facts'
``memory`` is null: unknown, not "nothing was saved".
"""

from __future__ import annotations

import hashlib
from collections import Counter
from datetime import datetime
from typing import TYPE_CHECKING, Annotated, Literal

import orjson
from pydantic import Field

from ..models import Record

if TYPE_CHECKING:
    from .models import Period

MAX_MEMORY_ROWS = 2_000
MAX_SETTLED_PROJECTS = 8
MAX_CHANGES = 5
MAX_ENDED = 5
MAX_LEANED_ON = 3
MAX_READ_ROWS = 100
MAX_STATEMENT_CHARACTERS = 280
MAX_QUOTE_CHARACTERS = 400

Text = Annotated[str, Field(max_length=65_536)]
Name = Annotated[str, Field(min_length=1, max_length=1_024)]


class RecordEvidence(Record):
    """One message a record cites, with the words it quotes."""

    chat_id: Name
    message_id: Name
    quote: Text


class MemoryRow(Record):
    """A record at its current revision, as the service's memory views read it."""

    source_id: Name
    node: Name
    id: Name
    revision: Annotated[int, Field(ge=1)]
    kind: Name
    body: Text
    state: Name | None = None
    review: Name | None = None
    project: Text | None = None
    project_key: Text | None = None
    project_name: Text | None = None
    agent: Name | None = None
    # Milliseconds since the epoch.
    first_saved_at: int
    ended_at: int | None = None
    evidence: RecordEvidence | None = None


class MemoryLink(Record):
    """A supersession made in the period: ``record_id`` replaced ``target_id``."""

    source_id: Name
    record_id: Name
    target_id: Name
    linked_at: int


class MemoryRead(Record):
    """A record agents asked for in the period, with how often and by whom."""

    record: MemoryRow
    asked: Annotated[int, Field(ge=1)]
    agents: Annotated[list[Name], Field(max_length=64)]


class MemoryRows(Record):
    records: Annotated[list[MemoryRow], Field(max_length=MAX_MEMORY_ROWS)]
    links: Annotated[list[MemoryLink], Field(max_length=MAX_MEMORY_ROWS)]
    # The records asked for most in the period; null when the service has no
    # read signal to count them from.
    reads: Annotated[list[MemoryRead], Field(max_length=MAX_READ_ROWS)] | None = None

    def fingerprint(self) -> str:
        """Changes when the memory the period saved or changed does.

        Reads are not part of it: they move whenever an agent asks.
        """
        rows = sorted(
            (row.model_dump(mode="json") for row in self.records),
            key=lambda row: (row["source_id"], row["id"]),
        )
        links = sorted(
            (link.model_dump(mode="json") for link in self.links),
            key=lambda link: (link["source_id"], link["record_id"], link["target_id"]),
        )
        return hashlib.sha256(
            orjson.dumps([rows, links], option=orjson.OPT_SORT_KEYS)
        ).hexdigest()

    def names(self) -> set[tuple[str, str]]:
        return {(row.source_id, row.id) for row in self.records}


class RecordRef(Record):
    source_id: str
    record_id: str


class CitedMessage(Record):
    """A message a record rests on: where to open it, and its quoted words."""

    source_id: str
    chat_id: str
    message_id: str
    quote: str


class CitedRecord(Record):
    """A record shown as a fact: its statement, and what it cites."""

    source_id: str
    node: str
    record_id: str
    kind: str
    statement: str
    truncated: bool = False
    project: str | None
    agent: str | None
    saved_at: str
    # Null when the record's evidence no longer holds or was never a message.
    evidence: CitedMessage | None


class SettledProject(Record):
    """Records first saved in the period for one project, with one of them."""

    # Null for records saved for no project.
    name: str | None
    records: int
    example: CitedRecord


class ChangedMind(Record):
    """A record the period replaced, and the one that replaced it."""

    was: CitedRecord
    now: CitedRecord
    changed_at: str


class EndedRecord(Record):
    """A record withdrawn in the period with nothing in its place."""

    record: CitedRecord
    ended_at: str


class LeanedOn(Record):
    """A record agents asked for in the period: how often, and which agents."""

    record: CitedRecord
    asked: int
    agents: list[str]


class MemoryFacts(Record):
    """Memory saved and changed in the period; every item cites its record."""

    kind: Literal["reflection_memory"] = "reflection_memory"
    # Records first saved in the period, and how many of them still stand.
    saved: int
    standing: int
    settled: list[SettledProject]
    changed_mind: list[ChangedMind]
    changes: int
    ended: list[EndedRecord]
    endings: int
    # The records agents asked for most in the period, most first; null when
    # the service sent no reads, empty when the log has none for the period.
    leaned_on: list[LeanedOn] | None = None


def project_name(value: str | None) -> str | None:
    """The last part of a project's address or path, as repositories are named."""
    if not value:
        return None
    name = value.rstrip("/\\").replace("\\", "/").rsplit("/", 1)[-1]
    return name.removesuffix(".git") or None


def facts(rows: MemoryRows | None, period: Period) -> MemoryFacts | None:
    if rows is None:
        return None
    start, end = period.bounds_ms()
    zone = period.zone
    labels = {
        row.project_key or row.project: row.project_name or project_name(row.project)
        for row in rows.records
    }
    counts = Counter(labels.values())
    labels = {
        key: f"{name} ({key})" if name is not None and counts[name] > 1 else name
        for key, name in labels.items()
    }

    def local(at: int) -> str:
        return datetime.fromtimestamp(at / 1000, zone).isoformat(timespec="seconds")

    def cited(row: MemoryRow) -> CitedRecord:
        evidence = row.evidence
        return CitedRecord(
            source_id=row.source_id,
            node=row.node,
            record_id=row.id,
            kind=row.kind,
            statement=row.body[:MAX_STATEMENT_CHARACTERS],
            truncated=len(row.body) > MAX_STATEMENT_CHARACTERS,
            project=row.project_name or project_name(row.project),
            agent=row.agent,
            saved_at=local(row.first_saved_at),
            evidence=None
            if evidence is None
            else CitedMessage(
                source_id=row.source_id,
                chat_id=evidence.chat_id,
                message_id=evidence.message_id,
                quote=evidence.quote[:MAX_QUOTE_CHARACTERS],
            ),
        )

    by_name = {(row.source_id, row.id): row for row in rows.records}
    saved = sorted(
        (row for row in rows.records if start <= row.first_saved_at < end),
        key=lambda row: (row.first_saved_at, row.source_id, row.id),
    )
    counted: Counter[str | None] = Counter(
        row.project_key or row.project for row in saved
    )
    examples: dict[str | None, MemoryRow] = {}
    for row in saved:
        name = row.project_key or row.project
        shown = examples.get(name)
        # The earliest record that still stands and cites a message, else the
        # earliest: the same history shows the same example.
        if shown is None or rank(row) < rank(shown):
            examples[name] = row
    settled = sorted(
        counted, key=lambda name: (-counted[name], name is None, name or "")
    )
    links = sorted(
        (
            link
            for link in rows.links
            if start <= link.linked_at < end
            and (link.source_id, link.record_id) in by_name
            and (link.source_id, link.target_id) in by_name
        ),
        key=lambda link: (-link.linked_at, link.source_id, link.record_id),
    )
    ended = sorted(
        (
            row
            for row in rows.records
            if row.state == "withdrawn"
            and row.ended_at is not None
            and start <= row.ended_at < end
        ),
        key=lambda row: (-(row.ended_at or 0), row.source_id, row.id),
    )
    return MemoryFacts(
        saved=len(saved),
        standing=sum(stands(row) for row in saved),
        settled=[
            SettledProject(
                name=labels[name],
                records=counted[name],
                example=cited(examples[name]),
            )
            for name in settled[:MAX_SETTLED_PROJECTS]
        ],
        changed_mind=[
            ChangedMind(
                was=cited(by_name[(link.source_id, link.target_id)]),
                now=cited(by_name[(link.source_id, link.record_id)]),
                changed_at=local(link.linked_at),
            )
            for link in links[:MAX_CHANGES]
        ],
        changes=len(links),
        ended=[
            EndedRecord(record=cited(row), ended_at=local(row.ended_at or 0))
            for row in ended[:MAX_ENDED]
        ],
        endings=len(ended),
        leaned_on=None
        if rows.reads is None
        else [
            LeanedOn(
                record=cited(read.record),
                asked=read.asked,
                agents=sorted(set(read.agents)),
            )
            for read in sorted(
                rows.reads,
                key=lambda read: (-read.asked, read.record.source_id, read.record.id),
            )[:MAX_LEANED_ON]
        ],
    )


def stands(row: MemoryRow) -> bool:
    return row.state not in {"superseded", "withdrawn"}


def rank(row: MemoryRow) -> tuple[bool, bool]:
    return (not stands(row), row.evidence is None)
