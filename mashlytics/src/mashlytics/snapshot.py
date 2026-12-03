"""Validate the source-scoped identities used by analytical joins."""

from .errors import AnalyticsError
from .models import Snapshot


def validate_identity(snapshot: Snapshot) -> None:
    sources = {source.id for source in snapshot.sources}
    if len(sources) != len(snapshot.sources) or any(not item for item in sources):
        raise AnalyticsError(
            "invalid_snapshot", "Invalid or duplicate source identity."
        )
    for name in ("chats", "messages", "turns", "memories"):
        records = getattr(snapshot, name)
        keys = {(record.source_id, record.id) for record in records}
        if len(keys) != len(records):
            raise AnalyticsError("invalid_snapshot", f"Duplicate {name} identity.")
        if any(not record.id or record.source_id not in sources for record in records):
            raise AnalyticsError("invalid_snapshot", "Invalid source or row identity.")

    chats = {(chat.source_id, chat.id) for chat in snapshot.chats}
    for record in [*snapshot.messages, *snapshot.turns]:
        if (record.source_id, record.chat_id) not in chats:
            raise AnalyticsError("invalid_snapshot", "Unknown conversation identity.")

    turns = {(turn.source_id, turn.id): turn for turn in snapshot.turns}
    ordinals: set[tuple[str, str, int]] = set()
    for message in snapshot.messages:
        ordinal = (message.source_id, message.chat_id, message.ordinal)
        if ordinal in ordinals:
            raise AnalyticsError("invalid_snapshot", "Duplicate message ordinal.")
        ordinals.add(ordinal)
        if message.turn_id is not None:
            turn = turns.get((message.source_id, message.turn_id))
            if turn is None or turn.chat_id != message.chat_id:
                raise AnalyticsError(
                    "invalid_snapshot", "Invalid message turn reference."
                )

    messages = {
        (message.source_id, message.id): message for message in snapshot.messages
    }
    memories = {(memory.source_id, memory.id): memory for memory in snapshot.memories}
    for evidence in snapshot.evidence:
        memory = memories.get((evidence.source_id, evidence.record_id))
        message = messages.get((evidence.source_id, evidence.message_id))
        if memory is None or memory.revision != evidence.revision:
            raise AnalyticsError(
                "invalid_snapshot", "Invalid evidence memory revision."
            )
        if message is None or message.chat_id != evidence.chat_id:
            raise AnalyticsError(
                "invalid_snapshot", "Invalid evidence message reference."
            )
