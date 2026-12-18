"""Capture complete original reflection contexts, using original synthetic builders."""

from __future__ import annotations

import hashlib
from datetime import datetime
from pathlib import Path

import orjson
from mash.insights.reflection import context, history
from mash.insights.reflection.memory import MemoryRows
from mash.insights.reflection.models import InterruptedChat, Period
from mash.insights.reflection.writeup_models import PromptScore, Pushback
from test_reflection import PERIOD, Builder, at, chat, november
from test_reflection_memory import settled

ROOT = Path(__file__).resolve().parents[6]


def capture(
    name: str,
    data,
    period=PERIOD,
    interruptions=None,
    memory=None,
    *,
    score=False,
    skipped=False,
) -> dict:
    selected = history.read(data, period)
    scores = None
    if score or skipped:
        candidates = context.scorable(selected)
        scores = Pushback(
            service="typesafe",
            model="synthetic-decision-model",
            scorer="paid-state-unchanged",
            threshold=0.5,
            input_tokens=1234,
            scores=[]
            if skipped
            else [
                PromptScore(ref=item.ref, input=item.input, score=0.9 if n % 2 else 0.5)
                for n, item in enumerate(candidates)
            ],
            skipped="too_many_prompts" if skipped else None,
        )
    result = context.build(selected, interruptions, scores, memory)
    return {
        "name": name,
        "dataset": data.model_dump(mode="json"),
        "period": period.model_dump(mode="json"),
        "interruptions": None
        if interruptions is None
        else [row.model_dump(mode="json") for row in interruptions],
        "scores": None if scores is None else scores.model_dump(mode="json"),
        "memory": None if memory is None else memory.model_dump(mode="json"),
        "context": result.model_dump(mode="json"),
    }


def projects():
    built = Builder()
    number = 0
    for name, count, headless in [
        ("alpha", 9, 1),
        ("beta", 8, 0),
        ("gamma", 7, 0),
        ("delta", 10, 0),
        ("epsilon", 8, 0),
    ]:
        for index in range(count):
            item = built.add(
                chat(
                    "s-laptop",
                    f"{name}-{index}",
                    project_key=f"repo:{name}",
                    project_name=name,
                    title="🦀" * 170 if index == 0 else None,
                    started="headless" if index < headless else "interactive",
                )
            )
            created = at(2, 0) + number * 60_000
            built.say(
                item,
                "user",
                f"Open the synthetic {name} item {index} carefully",
                created,
            )
            built.say(item, "assistant", "A masked synthetic response", created + 1)
            line = (
                "Always validate synthetic invoices before the final commit"
                if index % 2
                else "Always validate synthetic invoices before committing changes"
            )
            built.say(item, "user", line, created + 2)
            built.say(item, "assistant", "Completed the synthetic request", created + 3)
            number += 1
    return built.dataset()


def calendar(name: str, start: str, end: str, zone: str, created: str) -> dict:
    built = Builder()
    item = built.add(chat("s-laptop", name, title=""))
    built.say(
        item,
        "user",
        "Please inspect this synthetic calendar boundary carefully",
        int(datetime.fromisoformat(created).timestamp() * 1000),
    )
    return capture(name, built.dataset(), Period(start=start, end=end, time_zone=zone))


def main() -> None:
    data = november().dataset(
        excluded_automated_messages=3, warnings=["Synthetic coverage warning"]
    )
    interruptions = [
        InterruptedChat(source_id="s-laptop", chat_id="billing", count=count)
        for count in [1, 3, 4]
    ]
    interruptions += [InterruptedChat(source_id="s-desk", chat_id="billing", count=99)]
    cases = [
        capture("ordinary-unknown-signals", data),
        capture(
            "paid-memory-and-duplicate-interruptions",
            data,
            interruptions=interruptions,
            memory=settled(),
            score=True,
        ),
        capture("decision-service-skipped", data, interruptions=[], skipped=True),
        capture(
            "empty-with-known-empty-memory-reads",
            Builder().dataset(),
            interruptions=[],
            memory=MemoryRows(records=[], links=[], reads=[]),
        ),
        capture(
            "project-person-thresholds-ranking-and-headless",
            projects(),
            interruptions=[
                InterruptedChat(source_id="s-laptop", chat_id="alpha-0", count=8)
            ],
            score=True,
        ),
        calendar(
            "historical-offset-seconds",
            "1900-01-01T00:00:00Z",
            "1900-01-03T00:00:00Z",
            "Europe/Paris",
            "1900-01-01T00:00:00Z",
        ),
        calendar(
            "first-year",
            "0001-01-01T00:00:00Z",
            "0001-01-03T00:00:00Z",
            "UTC",
            "0001-01-01T12:00:00Z",
        ),
        calendar(
            "last-utc-day",
            "9999-12-30T00:00:00Z",
            "9999-12-31T12:00:00Z",
            "UTC",
            "9999-12-31T00:00:00Z",
        ),
    ]
    paths = [
        ROOT / f"insights/src/mash/insights/reflection/{name}.py"
        for name in ["context", "projects", "models"]
    ]
    output = Path(__file__).with_name("assembly_goldens.json")
    result = {
        "source_sha256": {
            str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in paths
        },
        "cases": cases,
    }
    output.write_bytes(orjson.dumps(result, option=orjson.OPT_INDENT_2) + b"\n")
    print(f"{len(cases)} complete actual reflection contexts -> {output}")


if __name__ == "__main__":
    main()
