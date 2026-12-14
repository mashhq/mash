"""Bounded model lookups over exactly the report's citable dialogue."""

import re
from typing import Annotated, Literal

from pydantic import Field, StringConstraints

from ..errors import AnalyticsError
from ..models import Message, Record
from ..reflection import history
from .section_service import ReportInput

Identifier = Annotated[str, StringConstraints(min_length=1, max_length=1024)]


class ReadChat(Record):
    kind: Literal["read_chat"]
    source_id: Identifier
    chat_id: Identifier
    message_id: Identifier | None = None


class Search(Record):
    kind: Literal["search"]
    query: Annotated[
        str, StringConstraints(strip_whitespace=True, min_length=1, max_length=200)
    ]
    by: Literal["reader", "agent"] | None = None


class LookupRequest(ReportInput):
    operation: Literal["document_lookup"]
    lookup: Annotated[ReadChat | Search, Field(discriminator="kind")]
    expected_source_revision: str
    expected_history_fingerprint: str


class Excerpt(Record):
    source_id: str
    chat_id: str
    message_id: str
    role: Literal["user", "assistant"]
    text: str
    clipped: bool


class LookupResult(Record):
    messages: list[Excerpt]
    more: bool


MAX_MESSAGES = 13
MAX_TEXT = 6000


def excerpt(message: Message, anchor: int = 0) -> Excerpt:
    start = max(0, anchor - MAX_TEXT // 2)
    text = message.content[start : start + MAX_TEXT]
    return Excerpt(
        source_id=message.source_id,
        chat_id=message.chat_id,
        message_id=message.id,
        role="user" if message.role == "user" else "assistant",
        text=text,
        clipped=len(text) < len(message.content),
    )


def execute(request: LookupRequest) -> LookupResult:
    source = history.read(
        request.dataset,
        request.period,
        exclude_subagents=request.definition.scope.exclude_subagents,
    )
    if (
        request.expected_source_revision != request.dataset.source_revision
        or request.expected_history_fingerprint != source.fingerprint()
    ):
        raise AnalyticsError(
            "report_evidence_changed",
            "The report's evidence changed. Reload before generating again.",
        )
    messages = sorted(
        source.messages.values(),
        key=lambda message: (message.source_id, message.chat_id, message.ordinal),
    )
    lookup = request.lookup
    if isinstance(lookup, ReadChat):
        messages = [
            message
            for message in messages
            if (message.source_id, message.chat_id)
            == (lookup.source_id, lookup.chat_id)
        ]
        start = 0
        if lookup.message_id is not None:
            position = next(
                (
                    i
                    for i, message in enumerate(messages)
                    if message.id == lookup.message_id
                ),
                None,
            )
            if position is None:
                return LookupResult(messages=[], more=False)
            start = max(0, position - MAX_MESSAGES // 2)
        return LookupResult(
            messages=[
                excerpt(message) for message in messages[start : start + MAX_MESSAGES]
            ],
            more=start > 0 or len(messages) > start + MAX_MESSAGES,
        )
    # Literal case-insensitive phrase search, never regex or semantic search.
    pattern = re.compile(re.escape(lookup.query), re.IGNORECASE)
    role = {"reader": "user", "agent": "assistant"}.get(lookup.by)
    found: list[Excerpt] = []
    for message in messages:
        if role is not None and message.role != role:
            continue
        match = pattern.search(message.content)
        if match is None:
            continue
        if len(found) == MAX_MESSAGES:
            return LookupResult(messages=found, more=True)
        found.append(excerpt(message, match.start()))
    return LookupResult(messages=found, more=False)
