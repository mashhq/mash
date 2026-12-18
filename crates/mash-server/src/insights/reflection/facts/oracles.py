"""Observe original reflection counting on made-up fork and calendar histories."""

from __future__ import annotations

import hashlib
from datetime import datetime
from pathlib import Path

import orjson
from mash.insights.models import Chat, Dataset, Message, Source
from mash.insights.reflection import context, history
from mash.insights.reflection.lineage import lineage
from mash.insights.reflection.models import Period

ROOT = Path(__file__).resolve().parents[6]


def milliseconds(value: str) -> int:
    return int(datetime.fromisoformat(value).timestamp() * 1000)


def dataset() -> Dataset:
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
    chats = [
        Chat(
            source_id="a",
            id="long",
            agent="codex",
            project_key="repo:a",
            project_name="Same",
        ),
        Chat(
            source_id="a",
            id="fork",
            agent="claude-code",
            project_key="repo:b",
            project_name="Same",
        ),
        Chat(
            source_id="b",
            id="fork",
            agent="codex",
            repository="https://example.test/team/zed.git/",
        ),
        Chat(
            source_id="a",
            id="headless",
            agent="codex",
            started="headless",
            project="C:\\work\\alpha\\",
        ),
        Chat(source_id="a", id="separate", agent="codex", project="/work/alpha"),
    ]
    # Exact time AND words indicate copies. The longest chat wins; separately
    # typed words at another time do not join the copied history.
    rows = [
        ("a", "long", "2026-11-02T01:00:00Z", "Check the synthetic widget carefully"),
        ("a", "fork", "2026-11-02T01:00:00Z", "Check the synthetic widget carefully"),
        ("b", "fork", "2026-11-02T01:00:00Z", "Check the synthetic widget carefully"),
        (
            "a",
            "long",
            "2026-11-02T02:00:00Z",
            "Keep this original instruction distinct",
        ),
        (
            "a",
            "long",
            "2026-11-02T02:00:00Z",
            "Keep this original instruction distinct",
        ),
        (
            "a",
            "separate",
            "2026-11-03T01:00:00Z",
            "Check the synthetic widget carefully",
        ),
        (
            "a",
            "headless",
            "2026-11-03T02:00:00Z",
            "Count automated session prompts in totals",
        ),
        ("a", "fork", "2026-11-04T04:59:59Z", "Read a second night in this fork"),
        ("b", "fork", "2026-11-04T05:00:00Z", "Five oclock is outside late hours"),
    ]
    messages = [
        Message(
            source_id=source,
            chat_id=chat,
            id=f"message-{ordinal}",
            ordinal=ordinal,
            role="user",
            content=text,
            created_at=milliseconds(created),
        )
        for ordinal, (source, chat, created, text) in enumerate(rows)
    ]
    return Dataset(
        source_revision="synthetic",
        sources=sources,
        chats=chats,
        messages=list(reversed(messages)),
        excluded_automated_messages=7,
    )


def observation(name: str, data: Dataset, period: Period) -> dict:
    selected = history.read(data, period)
    copied = lineage(selected.prompts)
    by_chat = selected.prompts_by_chat()
    own = {
        key: [p for p in prompts if not copied.is_copy(p.message)]
        for key, prompts in by_chat.items()
    }
    listed = sorted(
        selected.chats,
        key=lambda key: (-len(own[key]), context.first_time(by_chat[key]), key),
    )[:300]
    typed = [p for p in selected.prompts if not copied.is_copy(p.message)]
    return {
        "name": name,
        "dataset": data.model_dump(mode="json"),
        "period": period.model_dump(mode="json"),
        "roots": [[*key, *root] for key, root in sorted(copied.roots.items())],
        "copies": sorted(copied.copies),
        "own": [[*key, len(prompts)] for key, prompts in sorted(own.items())],
        "listed": listed,
        "repositories": [
            [*key, context.repository_of(selected, chat)]
            for key, chat in sorted(selected.chats.items())
        ],
        "numbers": context.numbers(
            selected, typed, len(selected.prompts) - len(typed)
        ).model_dump(mode="json"),
        "late_sessions": context.late_sessions(selected, own).model_dump(mode="json"),
    }


def main() -> None:
    data = dataset()
    cases = [
        observation(
            "copies-and-labels",
            data,
            Period(
                start="2026-11-01T00:00:00Z",
                end="2026-12-01T00:00:00Z",
                time_zone="UTC",
            ),
        )
    ]
    for name, start, end, zone in [
        ("empty", "2027-01-01T00:00:00Z", "2027-02-01T00:00:00Z", "UTC"),
        ("dst", "2026-10-24T00:00:00Z", "2026-10-27T00:00:00Z", "Europe/Berlin"),
        (
            "skipped-date",
            "2011-12-29T10:00:00Z",
            "2011-12-30T10:00:00Z",
            "Pacific/Apia",
        ),
        (
            "submillisecond",
            "1970-01-01T00:00:00.000100Z",
            "1970-01-01T00:00:00.000900Z",
            "UTC",
        ),
    ]:
        cases.append(
            observation(name, data, Period(start=start, end=end, time_zone=zone))
        )
    paths = [
        ROOT / f"insights/src/mash/insights/reflection/{name}.py"
        for name in ["context", "history", "lineage", "models"]
    ]
    output = {
        "source_sha256": {
            str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in paths
        },
        "cases": cases,
    }
    destination = Path(__file__).with_name("goldens.json")
    destination.write_bytes(orjson.dumps(output, option=orjson.OPT_INDENT_2) + b"\n")
    print(f"{len(cases)} actual reflection counting cases -> {destination}")


if __name__ == "__main__":
    main()
