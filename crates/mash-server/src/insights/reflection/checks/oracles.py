"""Capture real reflection checks on the existing synthetic Python journeys.

Run with the existing complete offline environment and PYTHONPATH naming
insights/src and insights/tests. This calls the original public functions;
it does not replace history, context, validators, counting or serialization.
"""

from __future__ import annotations

import copy
import hashlib
import platform
import sys
from pathlib import Path

import orjson
from mash.insights.errors import AnalyticsError
from mash.insights.reflection import context, history, sections
from mash.insights.reflection import writeup as checks
from mash.insights.reflection.writeup_models import (
    PromptScore,
    Pushback,
    ReflectionWriteup,
)
from test_reflection import PERIOD, at, chat, november, writeup
from test_reflection_memory import settled
from test_reflection_sections import (
    BILLING,
    automation,
    changed,
    project_month,
    repeated_month,
    tendency,
)

ROOT = Path(__file__).resolve().parents[6]


def capture(
    name, *, built=None, value=None, fields=None, dataset=None, scores=None, memory=None
):
    dataset = dataset if dataset is not None else (built or november()).dataset()
    selected = None if fields is None else frozenset(fields)
    held = history.read(dataset, PERIOD)
    facts = context.build(held, None, scores, memory)
    value = value if value is not None else writeup()
    error = None
    try:
        checks.validate(value, PERIOD, held, facts, fields=selected)
    except AnalyticsError as failure:
        error = {"code": failure.code, "message": str(failure)}
    counted = sections.with_counts(checks.with_shares(value, held), facts)
    return {
        "name": name,
        "dataset": dataset.model_dump(mode="json"),
        "period": PERIOD.model_dump(mode="json"),
        "facts": facts.model_dump(mode="json"),
        "writeup": value.model_dump(mode="json"),
        "fields": fields,
        "error": error,
        "still_cited": checks.still_cited(value, held),
        "counted": counted.model_dump(mode="json"),
    }


def modified(change):
    value = writeup().model_dump(mode="json")
    change(value)
    return ReflectionWriteup.model_validate(value)


def cases():
    yield capture("original-valid")
    for field, value in [
        ("headline", "x" * 91),
        ("summary", "\u001c\u001d\u001e\u001f"),
        ("headline", "🎨" * 90),
        ("headline", "🎨" * 91),
        ("source_revision", ""),
        ("generated_at", "yesterday"),
        ("generated_at", "2026-12-02T10:00:00"),
        ("generated_at", "2026-12-02"),
        ("generated_at", "20261202T100000+0000"),
        ("generated_at", "2026-W49-3🕐10:00:00,123456+00:00"),
        ("questions", []),
        ("observations", []),
        ("frictions", []),
        ("topics", []),
        ("areas", []),
    ]:
        yield capture(
            f"field-{field}-{len(str(value))}-{str(value)[:25]}",
            value=writeup(**{field: value}),
        )
    yield capture(
        "header-first-error",
        value=writeup(source_revision="", generated_at="yesterday", headline=""),
    )
    yield capture(
        "equivalent-period",
        value=writeup(
            period={
                "start": "2026-11-01T04:00:00Z",
                "end": "2026-12-01T05:00:00Z",
                "time_zone": "US/Eastern",
            }
        ),
    )
    yield capture(
        "different-period-zone",
        value=writeup(period=PERIOD.model_dump() | {"time_zone": "UTC"}),
    )
    yield capture(
        "topic-memberships",
        value=modified(
            lambda v: v["topics"][0].update(
                chats=[BILLING, BILLING, {"source_id": "s-desk", "chat_id": "billing"}]
            )
        ),
    )
    for quote in ["", "\u001c", "x" * 201, "half even", "half-even"]:
        yield capture(
            f"quote-text-{quote[:10]}",
            value=modified(
                lambda v, q=quote: v["observations"][0]["evidence"][0].update(quote=q)
            ),
        )
    for source, chat_id, message in [
        ("s-desk", "billing", "billing-m0"),
        ("s-laptop", "old", "old-m0"),
        ("s-laptop", "helper", "helper-m0"),
        ("s-desk", "web", "web-m3"),
    ]:
        yield capture(
            f"citation-{source}-{chat_id}-{message}",
            value=modified(
                lambda v, s=source, c=chat_id, m=message: v["observations"][0][
                    "evidence"
                ][0].update(source_id=s, chat_id=c, message_id=m)
            ),
        )
    masked = november().dataset()
    masked.messages[0].dialogue_text = "masked [secret] half-even"
    masked.messages[0].content = "raw unmasked token"
    yield capture("masked-dialogue-accepted", dataset=masked)
    yield capture(
        "raw-text-refused",
        dataset=masked,
        value=modified(
            lambda v: v["observations"][0]["evidence"][0].update(quote="raw unmasked")
        ),
    )
    yield capture(
        "areas-exact-original-errors",
        value=changed(
            areas=[
                {"area": "testing", "chats": [BILLING, BILLING]},
                {"area": "testing", "chats": [{"source_id": "s-x", "chat_id": "x"}]},
                {"area": "docs", "chats": [BILLING]},
                {"area": "ui_ux", "chats": []},
                {"area": "performance", "chats": [BILLING]},
            ]
        ),
    )
    yield capture(
        "area-shares-deduplicate-topic-shares-count",
        value=modified(
            lambda v: (
                v["topics"][0].update(chats=[BILLING, BILLING]),
                v["areas"][0].update(chats=[BILLING, BILLING], share=0.99),
            )
        ),
    )
    for action in [
        {"kind": "memory", "statement": ""},
        {"kind": "memory", "statement": "🕐" * 501},
        {"kind": "skill", "name": "Bad-Name", "body": ""},
        {"kind": "skill", "name": "good--name-", "body": "body"},
        {"kind": "skill", "name": "good", "body": " "},
        *(
            {"kind": "agents_md", "path": path, "diff": "+ x"}
            for path in [
                "../AGENTS.md",
                "/AGENTS.md",
                "\\AGENTS.md",
                "A/../AGENTS.md",
                "A\\AGENTS.md",
                "C:\\AGENTS.md",
                "./AGENTS.md",
                "AGENTS.md/",
                "agents.md",
            ]
        ),
    ]:
        yield capture(
            f"action-{len(str(action))}-{str(action)[:50]}",
            value=modified(
                lambda v, a=action: v["frictions"][0]["fix"].update(actions=[a])
            ),
        )
    broken = modified(
        lambda v: (
            v.update(headline="", summary="", topics=[], questions=[], areas=[]),
            v["observations"][0].update(title="", detail="", evidence=[]),
            v["frictions"][0].update(title="", detail="", evidence=[]),
        )
    )
    yield capture("aggregate-errors", value=broken)
    yield capture("selected-empty-ignores-sections", value=broken, fields=[])
    yield capture("selected-observations-only", value=broken, fields=["observations"])
    icons = modified(
        lambda v: (
            v["topics"][1].update(icon="sparkle"),
            v["frictions"][0]["fix"].update(icon="Wrench"),
            v["questions"][1].update(icon=""),
            v.update(time_pattern_icon="moon"),
        )
    )
    yield capture("unknown-icons-all-sections", value=icons)
    yield capture("icons-checked-even-selected-empty", value=icons, fields=[])
    built = project_month()
    own = tendency("shop0", "shop0-m0", "tidy the cart")
    yield capture(
        "project-habits-shares",
        built=built,
        value=changed(built, projects=[{"repository": "shop", "tendencies": [own]}]),
    )
    foreign = copy.deepcopy(own)
    foreign["evidence"] = [writeup().observations[0].evidence[0].model_dump()]
    foreign["title"] = ""
    yield capture(
        "project-foreign-and-order",
        built=built,
        value=changed(
            built, projects=[{"repository": "wrong", "tendencies": [foreign]}]
        ),
    )
    yield capture("project-missing", built=built, value=changed(built))
    repeated = repeated_month()
    yield capture(
        "automation-real-repeat-counts",
        built=repeated,
        value=changed(repeated, automations=[automation(1, "fmt1-m0")]),
    )
    bad = automation(2, "fmt0-m0")
    bad["instruction"] = ""
    bad["automation"]["draft"] = ""
    yield capture(
        "automation-deferred-errors",
        built=repeated,
        value=changed(repeated, automations=[bad, bad]),
    )
    foreign = automation(1, "fmt0-m0")
    foreign["evidence"] = [writeup().observations[0].evidence[0].model_dump()]
    yield capture(
        "automation-foreign-repeat-message",
        built=repeated,
        value=changed(repeated, automations=[foreign]),
    )
    empty = november().dataset().model_copy(update={"chats": [], "messages": []})
    yield capture("empty-period-zero-shares", dataset=empty)
    too_many = automation(1, "fmt0-m0")
    yield capture(
        "automation-overfull-with-duplicates",
        built=repeated,
        value=changed(repeated, automations=[too_many] * 5),
    )
    yield capture(
        "overfull-evidence-still-checks-each",
        value=modified(
            lambda v: v["observations"][0].update(
                evidence=[v["observations"][0]["evidence"][0]] * 6
            )
        ),
    )
    rounding = november()
    for index in range(30):
        item = rounding.add(chat("s-desk", f"round{index}"))
        rounding.say(item, "user", f"Independent request {index}", at(11, 12))
    yield capture("canonical-four-decimal-half-even-shares", built=rounding)
    held = history.read(november().dataset(), PERIOD)
    scores = Pushback(
        service="typesafe",
        model="jev-latest",
        scorer="scorer-1",
        threshold=0.5,
        input_tokens=1150,
        scores=[
            PromptScore(ref=candidate.ref, score=0.25 + 0.5 * position)
            for position, candidate in enumerate(context.scorable(held)[:2])
        ],
    )
    yield capture(
        "paid-facts-and-memory-remain-unchanged", scores=scores, memory=settled()
    )

    yield capture(
        "selected-empty-still-checks-header",
        value=writeup(source_revision=""),
        fields=[],
    )
    collision = november()
    other = collision.add(chat("s-desk", "billing"))
    collision.say(other, "user", "Unrelated same-ID conversation", at(12, 12))
    yield capture(
        "source-qualified-colliding-chat-and-message-ids",
        built=collision,
        value=modified(
            lambda v: v["observations"][0]["evidence"][0].update(source_id="s-desk")
        ),
    )
    projects = project_month()
    for item in projects.chats:
        if item.id in {"shop0", "shop1"}:
            item.project_key = f"key-{item.id}"
            item.project_name = "same-name"
    yield capture(
        "project-display-name-key-collision",
        built=projects,
        value=changed(
            projects,
            projects=[
                {
                    "repository": "same-name (key-shop0)",
                    "tendencies": [tendency("shop0", "shop0-m0", "tidy the cart")],
                }
            ],
        ),
    )


def main():
    paths = [
        "insights/src/mash/insights/reflection/" + name + ".py"
        for name in [
            "checks",
            "writeup",
            "writeup_models",
            "sections",
            "icons",
            "history",
            "context",
            "memory",
        ]
    ]
    paths.extend(
        f"insights/tests/{name}.py"
        for name in [
            "test_reflection",
            "test_reflection_sections",
            "test_reflection_memory",
        ]
    )
    corpus = {
        "provenance": "original Python functions; synthetic existing test journeys only",
        "python": platform.python_version(),
        "sources": {
            p: hashlib.sha256((ROOT / p).read_bytes()).hexdigest() for p in paths
        },
        "cases": list(cases()),
    }
    destination = Path(sys.argv[1])
    destination.write_bytes(orjson.dumps(corpus, option=orjson.OPT_INDENT_2))
    print(
        f"captured {len(corpus['cases'])} real outcomes; sha256={hashlib.sha256(destination.read_bytes()).hexdigest()}"
    )


if __name__ == "__main__":
    main()
