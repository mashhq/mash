"""Validate the source-scoped identities used by analytical joins."""

from .errors import AnalyticsError
from .models import ALL_TABLES, Snapshot


def validate_identity(snapshot: Snapshot) -> None:
    available = snapshot.available_tables()
    if "sources" not in available or any(
        getattr(snapshot, table) for table in ALL_TABLES - available
    ):
        raise AnalyticsError("invalid_snapshot", "Invalid loaded-table manifest.")
    sources = {source.id for source in snapshot.sources}
    if len(sources) != len(snapshot.sources) or any(not item for item in sources):
        raise AnalyticsError(
            "invalid_snapshot", "Invalid or duplicate source identity."
        )
    for name in ("chats", "messages", "turns", "memories", "tool_calls"):
        records = getattr(snapshot, name)
        keys = {(record.source_id, record.id) for record in records}
        if len(keys) != len(records):
            raise AnalyticsError("invalid_snapshot", f"Duplicate {name} identity.")
        if any(not record.id or record.source_id not in sources for record in records):
            raise AnalyticsError("invalid_snapshot", "Invalid source or row identity.")

    chats = {(chat.source_id, chat.id) for chat in snapshot.chats}
    for record in [*snapshot.messages, *snapshot.turns]:
        if not record.chat_id:
            raise AnalyticsError("invalid_snapshot", "Empty conversation identity.")
        if "chats" in available and (record.source_id, record.chat_id) not in chats:
            raise AnalyticsError("invalid_snapshot", "Unknown conversation identity.")

    turns = {(turn.source_id, turn.id): turn for turn in snapshot.turns}
    ordinals: set[tuple[str, str, int]] = set()
    for message in snapshot.messages:
        if message.turn_id == "":
            raise AnalyticsError("invalid_snapshot", "Empty turn identity.")
        ordinal = (message.source_id, message.chat_id, message.ordinal)
        if ordinal in ordinals:
            raise AnalyticsError("invalid_snapshot", "Duplicate message ordinal.")
        ordinals.add(ordinal)
        if message.turn_id is not None and "turns" in available:
            turn = turns.get((message.source_id, message.turn_id))
            if turn is None or turn.chat_id != message.chat_id:
                raise AnalyticsError(
                    "invalid_snapshot", "Invalid message turn reference."
                )

    messages = {
        (message.source_id, message.id): message for message in snapshot.messages
    }
    for tool in snapshot.tool_calls:
        if not tool.chat_id or tool.turn_id == "":
            raise AnalyticsError("invalid_snapshot", "Empty tool reference.")
        if "chats" in available and (tool.source_id, tool.chat_id) not in chats:
            raise AnalyticsError("invalid_snapshot", "Unknown tool conversation.")
        if tool.call_message_id is None and tool.result_message_id is None:
            raise AnalyticsError("invalid_snapshot", "Tool activity needs a message.")
        for message_id in (tool.call_message_id, tool.result_message_id):
            if message_id == "":
                raise AnalyticsError("invalid_snapshot", "Empty tool message identity.")
            if message_id is not None and "messages" in available:
                message = messages.get((tool.source_id, message_id))
                if message is None or message.chat_id != tool.chat_id:
                    raise AnalyticsError("invalid_snapshot", "Invalid tool message.")
        if tool.turn_id is not None and "turns" in available:
            turn = turns.get((tool.source_id, tool.turn_id))
            if turn is None or turn.chat_id != tool.chat_id:
                raise AnalyticsError("invalid_snapshot", "Invalid tool turn.")
        if tool.duration_message_id is not None and tool.duration_message_id not in {
            tool.call_message_id,
            tool.result_message_id,
        }:
            raise AnalyticsError("invalid_snapshot", "Invalid tool duration evidence.")
    memories = {(memory.source_id, memory.id): memory for memory in snapshot.memories}
    for evidence in snapshot.evidence:
        if evidence.source_id not in sources or not all(
            (evidence.record_id, evidence.message_id, evidence.chat_id)
        ):
            raise AnalyticsError("invalid_snapshot", "Invalid evidence source.")
        memory = memories.get((evidence.source_id, evidence.record_id))
        message = messages.get((evidence.source_id, evidence.message_id))
        if "memories" in available and (
            memory is None or memory.revision != evidence.revision
        ):
            raise AnalyticsError(
                "invalid_snapshot", "Invalid evidence memory revision."
            )
        if "messages" in available and (
            message is None or message.chat_id != evidence.chat_id
        ):
            raise AnalyticsError(
                "invalid_snapshot", "Invalid evidence message reference."
            )
