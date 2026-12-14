"""Inbox encoding and sequence validation, shared by both writing modes."""

# Recovery uses duplicate-key/constant hooks; keep the same strict JSON bytes
# for both writers and Rust's existing cross-language fixtures.
import json
from dataclasses import dataclass, field

from .models import JSON
from .validation import MAX_BYTES, MAX_MESSAGES, InvalidChat, identifier


def encode(value: JSON) -> bytes:
    try:
        encoded = json.dumps(
            value, ensure_ascii=False, allow_nan=False, separators=(",", ":")
        ).encode()
    except (TypeError, ValueError, UnicodeError, RecursionError) as error:
        raise InvalidChat("history must contain finite, UTF-8 JSON values") from error
    if len(encoded) > MAX_BYTES:
        raise InvalidChat("inbox file exceeds 256 MiB")
    return encoded


@dataclass
class Sequence:
    """Identity and ancestry of the prefix already published to an inbox file."""

    ids: set[str] = field(default_factory=set)

    def prepare(self, records: list[dict[str, JSON]]) -> list[dict[str, JSON]]:
        if len(self.ids) + len(records) > MAX_MESSAGES:
            raise InvalidChat("a chat may contain at most 100,000 messages")
        pending: set[str] = set()
        for offset, record in enumerate(records):
            identity = record.get("id")
            if not isinstance(identity, str):
                raise InvalidChat("message ID must be a string")
            identifier(identity)
            if identity in self.ids or identity in pending:
                raise InvalidChat(f"duplicate message ID: {identity}")
            context = record.get("context")
            if not isinstance(context, dict):
                raise InvalidChat(f"message {identity}: missing ancestry")
            parent = context.get("id")
            if context.get("kind") == "parent" and (
                not isinstance(parent, str)
                or parent not in self.ids
                and parent not in pending
            ):
                raise InvalidChat(
                    f"message {identity}: parent must name an earlier message"
                )
            record["ordinal"] = len(self.ids) + offset
            pending.add(identity)
        return records

    def accept(self, records: list[dict[str, JSON]]) -> None:
        for record in records:
            identity = record["id"]
            if not isinstance(identity, str):
                raise InvalidChat("message ID must be a string")
            self.ids.add(identity)
