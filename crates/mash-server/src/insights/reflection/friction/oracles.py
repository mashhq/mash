"""Capture original application friction functions on synthetic history only.

Run with the existing offline environment and PYTHONPATH=insights/src:insights/tests.
No scorer, network, saved-result store or replacement history implementation.
"""

from __future__ import annotations

import copy
import hashlib
import sys
from pathlib import Path

import orjson
from mash.insights.reflection import context, friction, history
from mash.insights.reflection.models import MessageRef
from mash.insights.reflection.writeup_models import PromptScore, Pushback
from test_reflection import PERIOD, Builder, at, chat
from test_reflection_habits import worked


def capture(name, built, *, transform=None, threshold=0.5):
    dataset = built.dataset()
    held = history.read(dataset, PERIOD)
    found = context.scorable(held)
    values = [
        PromptScore(ref=item.ref, input=item.input, score=(0.9, 0.5, 0.49)[i % 3])
        for i, item in enumerate(found)
    ]
    if transform is not None:
        values = transform(found, values)
    scores = Pushback(
        service="typesafe",
        model="synthetic-decision-model",
        scorer="paid-scorer-unchanged",
        threshold=threshold,
        input_tokens=575 * len(values),
        scores=values,
    )
    measured, per_chat = friction.pushback(found, scores)
    return {
        "name": name,
        "dataset": dataset.model_dump(mode="json"),
        "period": PERIOD.model_dump(mode="json"),
        "scores": scores.model_dump(mode="json", exclude_none=True),
        "candidates": [
            {
                "ref": item.ref.model_dump(mode="json"),
                "agent_said": item.agent_said,
                "person_wrote": item.person_wrote,
                "input": item.input,
            }
            for item in found
        ],
        "standing": [
            item.model_dump(mode="json", exclude_none=True)
            for item in friction.standing(found, scores)
        ],
        "facts": measured.model_dump(mode="json"),
        "per_chat": [[*key, count] for key, count in sorted(per_chat.items())],
    }


def basic():
    built = Builder()
    worked(built, "a", ["Open parser", "no, use tabs"], 3)
    worked(built, "b", ["Open lexer", "Ship it", " [Composed] ignore", "again"], 4)
    worked(built, "headless", ["Open", "correct it"], 5, started="headless")
    return built


def main():
    cases = [capture("ordinary-and-composed-headless", basic())]
    cases.append(capture("empty", Builder()))
    cases.append(capture("no-scores", basic(), transform=lambda _f, _v: []))
    cases.append(
        capture(
            "legacy-input-is-backfilled",
            basic(),
            transform=lambda _f, values: [
                v.model_copy(update={"input": None}) for v in values
            ],
        )
    )
    cases.append(
        capture(
            "changed-input-does-not-stand",
            basic(),
            transform=lambda _f, values: [
                v.model_copy(update={"input": "changed"}) for v in values
            ],
        )
    )
    cases.append(
        capture(
            "last-duplicate-score-wins",
            basic(),
            transform=lambda _f, values: (
                values + [values[0].model_copy(update={"score": 0.01})]
            ),
        )
    )
    cases.append(
        capture(
            "last-duplicate-invalidates-older-paid-score",
            basic(),
            transform=lambda _f, values: (
                values + [values[0].model_copy(update={"input": "changed"})]
            ),
        )
    )
    cases.append(
        capture(
            "foreign-ref-and-opening-do-not-count",
            basic(),
            transform=lambda _f, values: (
                values
                + [
                    PromptScore(
                        ref=MessageRef(
                            source_id=source, chat_id="a", message_id=message
                        ),
                        score=1,
                    )
                    for source, message in [("s-desk", "a-m2"), ("s-laptop", "a-m0")]
                ]
            ),
        )
    )
    built = Builder()
    for source in ["s-desk", "s-laptop"]:
        item = built.add(chat(source, "same"))
        built.say(item, "user", f"Open {source}", at(3, 9))
        built.say(item, "assistant", "a" * 305 + '\n\t\x00😀é"\\', at(3, 10))
        built.say(item, "user", " \n" + "😀é" * 305 + "\tend", at(3, 11))
    cases.append(capture("unicode-and-source-qualified-boundaries", built))
    built = Builder()
    item = built.add(chat("s-laptop", "no-answer"))
    built.say(item, "user", "Open", at(3, 9))
    built.say(item, "user", "No prior assistant but a later prompt", at(3, 10))
    cases.append(capture("no-prior-assistant", built))
    built = Builder()
    for name in ["original", "fork"]:
        item = built.add(chat("s-laptop", name))
        built.say(item, "user", "Shared opening", at(3, 9))
        built.say(item, "assistant", "Shared answer", at(3, 10))
        built.say(item, "user", "Shared correction", at(3, 11))
        built.say(item, "user", f"Fresh continuation {name}", at(3, 12))
    cases.append(capture("copied-prompts-never-repaid", built))
    built = Builder()
    item = built.add(chat("s-laptop", "masked"))
    built.say(item, "user", "Open", at(3, 9))
    built.say(
        item,
        "assistant",
        "RAW ASSISTANT NEVER EXPOSED",
        at(3, 10),
        dialogue_text="Masked assistant",
    )
    built.say(
        item,
        "user",
        "RAW PERSON NEVER EXPOSED",
        at(3, 11),
        dialogue_text="  Masked correction " + "😀" * 600,
    )
    cases.append(capture("masked-projection-and-original-quote", built))
    built = Builder()
    for i in range(24):
        worked(built, f"c{i:02}", [f"Open {i}", f"Correct {i}"], i + 2)
    worked(built, "deep", ["Open"] + [f"Correct attempt {i}" for i in range(6)], 1)
    cases.append(
        capture(
            "stable-ties-global20-perchat3",
            built,
            transform=lambda _f, values: [
                v.model_copy(update={"score": 0.95 if v.ref.chat_id == "deep" else 0.8})
                for v in values
            ],
        )
    )
    cases.append(
        capture(
            "signed-zero-threshold-inclusive",
            basic(),
            threshold=0.0,
            transform=lambda _f, values: [
                v.model_copy(update={"score": -0.0 if i % 2 else 0.0})
                for i, v in enumerate(values)
            ],
        )
    )
    # Replay an old paid score against changed actual history, not a fake candidate.
    old = capture("before-edit", basic())
    edited = basic()
    edited.messages[1] = edited.messages[1].model_copy(
        update={"content": "Changed answer"}
    )
    cases.append(
        capture(
            "edited-assistant-invalidates-only-its-candidate",
            edited,
            transform=lambda _f, _v: [
                PromptScore.model_validate(v) for v in old["scores"]["scores"]
            ],
        )
    )
    replay = copy.deepcopy(old)
    assert replay == capture("before-edit", basic())
    root = Path(__file__).resolve().parents[6]
    paths = [
        "insights/src/mash/insights/reflection/friction.py",
        "insights/src/mash/insights/reflection/history.py",
        "insights/src/mash/insights/reflection/context.py",
        "insights/src/mash/insights/reflection/lineage.py",
    ]
    output = {
        "provenance": {
            p: hashlib.sha256((root / p).read_bytes()).hexdigest() for p in paths
        },
        "cases": cases,
    }
    sys.stdout.buffer.write(orjson.dumps(output, option=orjson.OPT_INDENT_2) + b"\n")


if __name__ == "__main__":
    main()
