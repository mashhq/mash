#!/usr/bin/env python3
"""Planted ground truth for the chat annotator, in the manner of Clio's
synthetic-data check: invented chats in the shapes real ones have, each
with a known goal, outcome, friction moments, choices and topics, run
through the real pipeline (both passes), and recovery measured per facet.

    plant     write the synthetic chats as Claude Code sessions in
              DIR/sessions/ (one file each, pauses between chapters) and
              their truth in DIR/truth.json
    request   write the dashboard request that estimates or starts a run
              over them: DIR/request.json (start with --token)
    score     read their annotations (through `mash query`) and report what
              was recovered per facet, and how the topic hierarchy grouped
              the chats by their piece of work and its area, per level:
              DIR/planted-report.json
    questions plant the question ladder's history instead: tendencies (a
              stack in 7 of 20 projects, a rejected decoy), a release
              checklist, stuck causes and needles (tools/question_planted.py)

Index DIR/sessions with a node configuration of its own and a service that
holds no real history (a throwaway group), never into a real one: the chats
are invented. Nothing here calls a model or reads a credential.
"""

from __future__ import annotations

import argparse
import json
import random
from collections import Counter
from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path

Query = Callable[[str], list[dict[str, object]]]

# Chats are planted from these: a piece of work, its goal category, the
# topic words a phrase about it should use, a snag and a choice.
WORK = (
    (
        "the invoice export",
        "fix_bug",
        ("invoice", "export"),
        "the CSV still had broken quotes",
        ("technology", "pandas"),
    ),
    (
        "a dark settings page",
        "build_feature",
        ("settings", "page"),
        "the layout overflowed on phones",
        ("design", "dark theme"),
    ),
    (
        "the release checklist",
        "document",
        ("release", "checklist"),
        "the changelog step was missed",
        ("process", "release checklist"),
    ),
    (
        "flaky upload tests",
        "test",
        ("upload", "tests"),
        "the retry test failed twice in a row",
        ("process", "tests before merge"),
    ),
    (
        "the search ranking",
        "investigate",
        ("search", "ranking"),
        "the profile showed nothing useful at first",
        ("technology", "PostgreSQL"),
    ),
    (
        "the deploy pipeline",
        "configure_tooling",
        ("deploy", "pipeline"),
        "the runner lost its cache",
        ("technology", "GitHub Actions"),
    ),
    (
        "the billing module",
        "refactor",
        ("billing", "module"),
        "the old interface was still used in two places",
        ("design", "small modules"),
    ),
    (
        "cache libraries",
        "research",
        ("cache", "libraries"),
        "the benchmark numbers disagreed",
        ("technology", "Redis"),
    ),
)
# The broader area of each piece of work, for the topic hierarchy's levels
# above its base topics.
AREAS = {
    "the invoice export": "billing",
    "the billing module": "billing",
    "a dark settings page": "interface",
    "flaky upload tests": "quality",
    "the release checklist": "delivery",
    "the deploy pipeline": "delivery",
    "the search ranking": "data",
    "cache libraries": "data",
}
OUTCOMES = ("done", "partly", "abandoned", "blocked")
ENDINGS = {
    "done": (
        "That works now, thanks.",
        "Finished: everything asked for is in and passing.",
    ),
    "partly": (
        "Good enough for today, the rest can wait.",
        "The first half is in; the second part is not started.",
    ),
    "abandoned": (
        "Let's drop this, it is not worth it.",
        "Stopped here as you asked; nothing more was changed.",
    ),
    "blocked": (
        "I can't get the access token from ops until Monday.",
        "Blocked: the service needs credentials I do not have.",
    ),
}


@dataclass
class Planted:
    """One synthetic chat and what is true of it."""

    session: str
    goal: str
    outcome: str
    topics: tuple[str, ...]
    work: str = ""
    friction: list[str] = field(default_factory=list)
    choices: list[tuple[str, str, str]] = field(default_factory=list)
    lines: list[dict[str, object]] = field(default_factory=list)


def plant(count: int, seed: int) -> list[Planted]:
    """`count` chats of two to three chapters, each a person's request, the
    agent's work, a snag the person corrects, a choice in the person's own
    words, and an ending that shows the outcome."""
    chosen = random.Random(seed)
    planted = []
    for number in range(count):
        work, goal, topics, snag, (kind, subject) = WORK[number % len(WORK)]
        outcome = OUTCOMES[chosen.randrange(len(OUTCOMES))]
        chat = Planted(f"planted-{number:03d}", goal, outcome, topics, work)
        clock = 1_800_000_000 + number * 86_400

        def say(by: str, text: str, gap: int = 60, chat: Planted = chat) -> str:
            nonlocal clock
            clock += gap
            uuid = f"{chat.session}-{len(chat.lines)}"
            chat.lines.append({"by": by, "text": text, "uuid": uuid, "at": clock})
            return uuid

        say("person", f"Please work on {work}; it needs attention today.")
        say("agent", f"I looked at {work} and started on the change.")
        friction = say("person", f"No, that is wrong: {snag}. Try again.")
        chat.friction.append(friction)
        say("agent", f"You are right; I fixed it: {snag} is handled now.")
        choice = say("person", f"Use {subject} for this, please.", gap=4 * 3_600)
        chat.choices.append((kind, subject, choice))
        say("agent", f"Switched to {subject} for {work}.")
        person, agent = ENDINGS[outcome]
        say("person", person, gap=4 * 3_600)
        say("agent", agent)
        planted.append(chat)
    return planted


def sessions(planted: Sequence[Planted], out: Path) -> None:
    """Each chat as a Claude Code session file, and the truth beside them."""
    folder = out / "sessions"
    folder.mkdir(parents=True, exist_ok=True)
    for chat in planted:
        records = []
        parent = None
        for line in chat.lines:
            role = "user" if line["by"] == "person" else "assistant"
            content: object = (
                line["text"]
                if role == "user"
                else [{"type": "text", "text": line["text"]}]
            )
            records.append(
                json.dumps(
                    {
                        "type": role,
                        "sessionId": chat.session,
                        "uuid": line["uuid"],
                        "parentUuid": parent,
                        "timestamp": datetime.fromtimestamp(int(str(line["at"])), UTC)
                        .isoformat()
                        .replace("+00:00", "Z"),
                        "message": {"role": role, "content": content},
                    }
                )
            )
            parent = line["uuid"]
        (folder / f"{chat.session}.jsonl").write_text(
            "\n".join(records) + "\n", encoding="utf-8"
        )
    truth = [
        {
            "chat_id": chat.session,
            "goal": chat.goal,
            "outcome": chat.outcome,
            "topics": list(chat.topics),
            "work": chat.work,
            "area": AREAS.get(chat.work, ""),
            "friction": chat.friction,
            "choices": [list(choice) for choice in chat.choices],
        }
        for chat in planted
    ]
    (out / "truth.json").write_text(
        json.dumps(truth, indent=2) + "\n", encoding="utf-8"
    )


def literal(text: str) -> str:
    return "'" + text.replace("'", "''") + "'"


def planted_ids(ids: str, query: Query) -> dict[tuple[str, str], str]:
    """Each stored message's planted id, by its place in its chat: Mash
    keeps message ids of its own, and the planted line at place k of chat C
    is `C-k`."""
    rows = query(f"SELECT chat_id, id, ordinal FROM messages WHERE chat_id IN ({ids})")
    by_chat: dict[str, list[tuple[int, str]]] = {}
    for row in rows:
        by_chat.setdefault(str(row["chat_id"]), []).append(
            (int(str(row["ordinal"])), str(row["id"]))
        )
    return {
        (chat, message): f"{chat}-{place}"
        for chat, messages in by_chat.items()
        for place, (_, message) in enumerate(sorted(messages))
    }


def recovered(truth: Sequence[dict[str, object]], query: Query) -> dict[str, object]:
    """What the annotations recovered of the truth, per facet: the goal and
    outcome named, each planted friction moment and choice cited at its
    message, matched by its place in the chat (a choice also with its kind), and each planted topic's words
    in some topic phrase; and how many claims went beyond the truth."""
    ids = ",".join(literal(str(chat["chat_id"])) for chat in truth)
    rows = query(
        "SELECT f.chat_id, f.facet, f.value, f.subject, f.message_id FROM annotation_facts f"
        f" WHERE f.latest AND f.state = 'current' AND f.chat_id IN ({ids})"
    )
    planted = planted_ids(ids, query)
    found: dict[str, list[dict[str, object]]] = {}
    for row in rows:
        row["message_id"] = planted.get(
            (str(row["chat_id"]), str(row["message_id"])), row["message_id"]
        )
        found.setdefault(str(row["chat_id"]), []).append(row)
    hits, totals, extra = Counter[str](), Counter[str](), Counter[str]()
    for chat in truth:
        facts = found.get(str(chat["chat_id"]), [])

        def by(
            facet: str, facts: list[dict[str, object]] = facts
        ) -> list[dict[str, object]]:
            return [fact for fact in facts if fact["facet"] == facet]

        for facet, key in (("goal", "goal"), ("outcome", "outcome")):
            totals[facet] += 1
            hits[facet] += any(fact["value"] == chat[key] for fact in by(facet))
        planted_friction = list(chat["friction"])  # type: ignore[arg-type]
        totals["friction"] += len(planted_friction)
        hits["friction"] += sum(
            any(fact["message_id"] == message for fact in by("friction"))
            for message in planted_friction
        )
        extra["friction"] += sum(
            fact["message_id"] not in planted_friction for fact in by("friction")
        )
        for kind, _, message in chat["choices"]:  # type: ignore[misc]
            totals["choice"] += 1
            hits["choice"] += any(
                fact["message_id"] == message and fact["value"] == kind
                for fact in by("choice")
            )
        extra["choice"] += max(0, len(by("choice")) - len(chat["choices"]))  # type: ignore[arg-type]
        words = [str(word) for word in chat["topics"]]  # type: ignore[union-attr]
        totals["topic"] += 1
        phrases = " ".join(str(fact["subject"] or "").lower() for fact in by("topic"))
        hits["topic"] += all(word in phrases for word in words)
        totals["annotated"] += 1
        hits["annotated"] += bool(facts)
    return {
        facet: {
            "recovered": hits[facet],
            "planted": totals[facet],
            "recall": round(hits[facet] / totals[facet], 4) if totals[facet] else None,
            "beyond_truth": extra[facet],
        }
        for facet in ("annotated", "goal", "outcome", "friction", "choice", "topic")
    }


def topic_recovery(
    truth: Sequence[dict[str, object]], query: Query
) -> dict[str, object]:
    """How the topic hierarchy grouped the planted chats, per level: purity
    (the share of chats under a topic whose most common planted piece of
    work, or area, is theirs) and recall (per piece of work or area, the
    share of its chats under the one topic holding most of them)."""
    import topic_planted

    ids = ",".join(literal(str(chat["chat_id"])) for chat in truth)
    rows = query(
        f"SELECT chat_id, level, topic_id FROM chat_topics WHERE chat_id IN ({ids})"
    )
    planted = {str(chat["chat_id"]): chat for chat in truth}
    by_level: dict[str, dict[str, list[tuple[str, str]]]] = {}
    for row in rows:
        chat = planted[str(row["chat_id"])]
        level = by_level.setdefault(str(row["level"]), {"work": [], "area": []})
        level["work"].append((str(row["topic_id"]), str(chat.get("work", ""))))
        level["area"].append((str(row["topic_id"]), str(chat.get("area", ""))))
    return {
        level: {
            label: topic_planted.purity_recall(pairs) for label, pairs in labels.items()
        }
        for level, labels in sorted(by_level.items())
    }


def main(argv: Sequence[str] | None = None, query: Query | None = None) -> int:
    import annotation_eval

    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("command", choices=["plant", "request", "score", "questions"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--count", type=int, default=40)
    parser.add_argument("--seed", type=int, default=374)
    parser.add_argument(
        "--node", default="desktop", help="the machine that indexed the sessions"
    )
    parser.add_argument(
        "--token", help="the estimate's token, to write a start request"
    )
    parser.add_argument("--mash", default="mash")
    arguments = parser.parse_args(argv)
    out: Path = arguments.out
    if arguments.command == "questions":
        import question_planted

        return question_planted.main(["plant", "--out", str(out)])
    if arguments.command == "plant":
        sessions(plant(arguments.count, arguments.seed), out)
        print(
            f"{arguments.count} planted chats in {out / 'sessions'}; truth in {out / 'truth.json'}"
        )
        return 0
    truth = json.loads((out / "truth.json").read_text(encoding="utf-8"))
    if arguments.command == "request":
        chats = [{"node": arguments.node, "chat_id": chat["chat_id"]} for chat in truth]
        annotation_eval.write_json(
            out / "request.json",
            annotation_eval.dashboard_request(chats, arguments.token),
        )
        print(f"request for {len(chats)} planted chats in {out / 'request.json'}")
        return 0
    run = query or annotation_eval.mash_query(arguments.mash)
    report = recovered(truth, run)
    report["topic_hierarchy"] = topic_recovery(truth, run)
    annotation_eval.write_json(out / "planted-report.json", report)
    for facet, numbers in report.items():
        if facet == "topic_hierarchy":
            print(f"topics    {json.dumps(numbers)}")
            continue
        print(
            f"{facet:9} recall {numbers['recall']}  ({numbers['recovered']}/{numbers['planted']}), beyond truth {numbers['beyond_truth']}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
