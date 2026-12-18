"""Capture the original bounded reflection sample on made-up dialogue."""

from __future__ import annotations

import hashlib
from pathlib import Path

import orjson
from mash.insights.models import Chat, Dataset, Message, Source
from mash.insights.reflection import context, history, sample
from mash.insights.reflection.lineage import lineage
from mash.insights.reflection.models import Period

ROOT = Path(__file__).resolve().parents[6]
PERIOD = Period(
    start="2026-11-01T00:00:00Z", end="2026-12-01T00:00:00Z", time_zone="UTC"
)


def dataset(chats: int, prompts: int, long: bool = False) -> Dataset:
    sources = [
        Source(
            id=name,
            node=name,
            revision=1,
            record_revision="r",
            schema_version=53,
            coverage="complete",
        )
        for name in ["a", "b"]
    ]
    rows = []
    messages = []
    for chat_number in range(chats):
        source = sources[chat_number % 2].id
        chat = f"chat-{chat_number // 2}"
        rows.append(
            Chat(
                source_id=source,
                id=chat,
                agent="codex",
                repository=f"https://example.test/team/repo-{chat_number % 3}.git",
                started="headless" if chat_number == 3 else "interactive",
            )
        )
        for index in range(prompts):
            text = f"Inspect synthetic widget number {chat_number} at step {index} carefully."
            if long:
                text += "🦀 café_İ's résumé 0123 " * 100
            elif index == 1:
                text = "yes please continue with the same next steps"
            elif index == 2:
                text = "短い四つの語ではない"
            for role_number, (role, content) in enumerate(
                [
                    ("user", text),
                    (
                        "assistant",
                        f"Synthetic reply to {chat_number}:{index} "
                        + ("é" * 700 if long else "done"),
                    ),
                ]
            ):
                ordinal = index * 2 + role_number
                messages.append(
                    Message(
                        source_id=source,
                        chat_id=chat,
                        id=f"{chat}:message-{ordinal}",
                        ordinal=ordinal,
                        role=role,
                        content=content,
                        created_at=1_793_491_200_000 + chat_number * 1000 + ordinal,
                    )
                )
    return Dataset(
        source_revision="synthetic",
        sources=sources,
        chats=rows,
        messages=list(reversed(messages)),
    )


def observe(name: str, data: Dataset) -> dict:
    selected = history.read(data, PERIOD)
    copied = lineage(selected.prompts)
    grouped = selected.prompts_by_chat()
    own = {
        key: sum(not copied.is_copy(prompt.message) for prompt in prompts)
        for key, prompts in grouped.items()
    }
    listed = sorted(
        selected.chats,
        key=lambda key: (-own[key], context.first_time(grouped[key]), key),
    )[:300]
    person = [key for key in listed if selected.chats[key].started != "headless"]
    result = sample.sample(
        selected,
        grouped,
        person,
        copied,
        lambda key: context.repository_of(selected, selected.chats[key]),
    )
    return {
        "name": name,
        "dataset": data.model_dump(mode="json"),
        "sample": [item.model_dump(mode="json") for item in result],
    }


def main() -> None:
    copied = dataset(6, 9)
    # A fork carries the original prompt's timestamp and text under new IDs.
    original = next(
        row
        for row in copied.messages
        if row.source_id == "a" and row.chat_id == "chat-0" and row.ordinal == 0
    )
    fork = next(
        row
        for row in copied.messages
        if row.source_id == "b" and row.chat_id == "chat-0" and row.ordinal == 0
    )
    fork.content = original.content
    fork.created_at = original.created_at
    consecutive = dataset(1, 4)
    # Two user prompts before one reply: the same reply is sampled with each.
    consecutive.messages = [row for row in consecutive.messages if row.ordinal != 1]
    next(
        row for row in consecutive.messages if row.ordinal == 2
    ).content = "Please verify this second synthetic instruction carefully"
    cases = [
        observe("rotation-copies-headless-source-collisions", copied),
        observe("shared-following-reply", consecutive),
        observe("message-cap", dataset(20, 6)),
        observe("unicode-total-character-cap", dataset(1, 40, long=True)),
        observe("empty", dataset(0, 0)),
    ]
    texts = [
        "",
        "continue",
        "yes please continue with the same next steps",
        "Please inspect this unusual widget carefully",
        "'___' 1 2 3 " + "!" * 20,
        "Straße İΣς résumé keeper",
        "go ahead now same again",
        "'" * 20,
    ]
    source = ROOT / "insights/src/mash/insights/reflection/sample.py"
    result = {
        "source_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
        "period": PERIOD.model_dump(mode="json"),
        "cases": cases,
        "substantive": [[text, sample.substantive(text)] for text in texts],
        "spread": [sample.spread(count) for count in range(16)],
    }
    output = Path(__file__).with_name("goldens.json")
    output.write_bytes(orjson.dumps(result, option=orjson.OPT_INDENT_2) + b"\n")
    print(
        f"{len(cases)} complete samples, {len(texts)} substantive and16spread cases -> {output}"
    )


if __name__ == "__main__":
    main()
