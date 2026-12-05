"""Validate the source-scoped identities used by analytical joins."""

from .errors import AnalyticsError
from .models import Dataset


def validate_identity(dataset: Dataset) -> None:
    sources = {source.id for source in dataset.sources}
    if len(sources) != len(dataset.sources) or any(not item for item in sources):
        raise AnalyticsError("invalid_dataset", "Invalid or duplicate source identity.")
    for name in ("chats", "messages", "turns", "memories", "tool_calls"):
        records = getattr(dataset, name)
        keys = {(record.source_id, record.id) for record in records}
        if len(keys) != len(records):
            raise AnalyticsError("invalid_dataset", f"Duplicate {name} identity.")
        if any(not record.id or record.source_id not in sources for record in records):
            raise AnalyticsError("invalid_dataset", "Invalid source or row identity.")

    chats = {(chat.source_id, chat.id) for chat in dataset.chats}
    for record in [*dataset.messages, *dataset.turns]:
        if not record.chat_id:
            raise AnalyticsError("invalid_dataset", "Empty conversation identity.")
        if (record.source_id, record.chat_id) not in chats:
            raise AnalyticsError("invalid_dataset", "Unknown conversation identity.")

    turns = {(turn.source_id, turn.id): turn for turn in dataset.turns}
    ordinals: set[tuple[str, str, int]] = set()
    for message in dataset.messages:
        if message.turn_id == "":
            raise AnalyticsError("invalid_dataset", "Empty turn identity.")
        ordinal = (message.source_id, message.chat_id, message.ordinal)
        if ordinal in ordinals:
            raise AnalyticsError("invalid_dataset", "Duplicate message ordinal.")
        ordinals.add(ordinal)
        if message.turn_id is not None:
            turn = turns.get((message.source_id, message.turn_id))
            if turn is None or turn.chat_id != message.chat_id:
                raise AnalyticsError(
                    "invalid_dataset", "Invalid message turn reference."
                )

    messages = {
        (message.source_id, message.id): message for message in dataset.messages
    }
    for tool in dataset.tool_calls:
        if not tool.chat_id or tool.turn_id == "":
            raise AnalyticsError("invalid_dataset", "Empty tool reference.")
        if (tool.source_id, tool.chat_id) not in chats:
            raise AnalyticsError("invalid_dataset", "Unknown tool conversation.")
        if tool.call_message_id is None and tool.result_message_id is None:
            raise AnalyticsError("invalid_dataset", "Tool activity needs a message.")
        for message_id in (tool.call_message_id, tool.result_message_id):
            if message_id == "":
                raise AnalyticsError("invalid_dataset", "Empty tool message identity.")
            if message_id is not None:
                message = messages.get((tool.source_id, message_id))
                if message is None or message.chat_id != tool.chat_id:
                    raise AnalyticsError("invalid_dataset", "Invalid tool message.")
        if tool.turn_id is not None:
            turn = turns.get((tool.source_id, tool.turn_id))
            if turn is None or turn.chat_id != tool.chat_id:
                raise AnalyticsError("invalid_dataset", "Invalid tool turn.")
        if tool.duration_message_id is not None and tool.duration_message_id not in {
            tool.call_message_id,
            tool.result_message_id,
        }:
            raise AnalyticsError("invalid_dataset", "Invalid tool duration evidence.")
    memories = {(memory.source_id, memory.id): memory for memory in dataset.memories}
    for evidence in dataset.evidence:
        if evidence.source_id not in sources or not all(
            (evidence.record_id, evidence.message_id, evidence.chat_id)
        ):
            raise AnalyticsError("invalid_dataset", "Invalid evidence source.")
        memory = memories.get((evidence.source_id, evidence.record_id))
        message = messages.get((evidence.source_id, evidence.message_id))
        if memory is None or memory.revision != evidence.revision:
            raise AnalyticsError("invalid_dataset", "Invalid evidence memory revision.")
        if message is None or message.chat_id != evidence.chat_id:
            raise AnalyticsError(
                "invalid_dataset", "Invalid evidence message reference."
            )
