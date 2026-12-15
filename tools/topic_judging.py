#!/usr/bin/env python3
"""Judge packets for topic names, and the scores read from verdicts, as
Clio's manual review rated cluster titles and assignments.

    packets   write DIR/name-packets/topic-NNNN.json: one topic each, its
              title and description, its members (phrases of a base topic,
              titles of a broader one's topics) and its siblings' titles,
              with what a judge is asked; from DIR/assignments.json (the
              synthetic check) or, with --real, the group's topics read
              through `mash query`
    score     read DIR/name-verdicts/*.json and write DIR/name-report.json:
              per level, mean specificity and accuracy (1 to 5), the share
              of names judged accurate (4 or 5), and the share of members
              judged misplaced

A judge returns one verdict per packet, as VERDICT_SCHEMA describes. Real
packets hold topic phrases written from the person's chats: keep them on
the machine, under mash-artifacts, and report only the scores.
"""

from __future__ import annotations

import argparse
import json
from collections import defaultdict
from collections.abc import Callable, Sequence
from pathlib import Path

INSTRUCTIONS = (
    "You judge the name a pipeline gave a group of topics from one person's chats with "
    "their coding agents. Read the members (topic phrases, or the titles of narrower topics) "
    "and the siblings (other groups under the same broader topic). Rate: specific, 1 to 5, how "
    "precisely the title says what the members are about (1: could name almost anything, such "
    "as 'Software development'; 5: names the shared subject, such as 'Qdrant collection "
    "migrations'), and whether it tells the group apart from its siblings; accurate, 1 to 5, how "
    "well title and description fit the members (5: every member, 3: most, 1: few). List in "
    "misplaced the members that do not belong under this title. Return one JSON object as the "
    "schema says, and nothing else."
)

VERDICT_SCHEMA = {
    "type": "object",
    "required": ["topic", "judge", "specific", "accurate", "misplaced"],
    "properties": {
        "topic": {"type": "string"},
        "judge": {"type": "string"},
        "specific": {"type": "integer", "minimum": 1, "maximum": 5},
        "accurate": {"type": "integer", "minimum": 1, "maximum": 5},
        "misplaced": {"type": "array", "items": {"type": "string"}},
        "note": {"type": "string"},
    },
}

MEMBERS = 30

Query = Callable[[str], list[dict[str, object]]]


def from_assignments(assigned: dict[str, object]) -> list[dict[str, object]]:
    """Topics with their members, from the synthetic check's output."""
    topics = {str(t["id"]): dict(t) for t in assigned["topics"]}  # type: ignore[union-attr,call-overload]
    members: dict[str, list[str]] = defaultdict(list)
    for row in assigned["phrases"]:  # type: ignore[union-attr]
        base = row["path"].get("0")
        if base is not None and row["phrase"] not in members[base]:
            members[base].append(str(row["phrase"]))
    for topic in topics.values():
        parent = topic.get("parent_id")
        if parent is not None and topic.get("title"):
            members[str(parent)].append(str(topic["title"]))
    return [
        {**topic, "members": members[id_][:MEMBERS]} for id_, topic in topics.items()
    ]


def from_history(query: Query) -> list[dict[str, object]]:
    """The group's topics with their members, read through `mash query`."""
    topics = query(
        "SELECT topic_id AS id, level, parent_id, title, description FROM topics"
    )
    phrases = query(
        "SELECT topic_id, phrase, count(*) AS uses FROM topic_phrases "
        "WHERE topic_id IS NOT NULL GROUP BY topic_id, phrase ORDER BY uses DESC, phrase"
    )
    members: dict[str, list[str]] = defaultdict(list)
    for row in phrases:
        members[str(row["topic_id"])].append(str(row["phrase"]))
    for topic in topics:
        if topic.get("parent_id") is not None and topic.get("title"):
            members[str(topic["parent_id"])].append(str(topic["title"]))
    return [
        {**topic, "members": members[str(topic["id"])][:MEMBERS]} for topic in topics
    ]


def packets(topics: Sequence[dict[str, object]]) -> list[dict[str, object]]:
    """One packet per named topic, with its siblings' titles."""
    by_parent: dict[object, list[str]] = defaultdict(list)
    for topic in topics:
        if topic.get("title"):
            by_parent[topic.get("parent_id")].append(str(topic["title"]))
    return [
        {
            "topic": topic["id"],
            "level": topic["level"],
            "title": topic["title"],
            "description": topic.get("description"),
            "members": topic["members"],
            "siblings": [
                title
                for title in by_parent[topic.get("parent_id")]
                if title != topic["title"]
            ][:20],
            "instructions": INSTRUCTIONS,
            "verdict_schema": VERDICT_SCHEMA,
        }
        for topic in topics
        if topic.get("title") and topic["members"]
    ]


def score(
    packets: Sequence[dict[str, object]], verdicts: Sequence[dict[str, object]]
) -> dict[str, object]:
    """Per level: mean ratings, the share judged accurate and the share of
    members judged misplaced."""
    by_topic = {str(packet["topic"]): packet for packet in packets}
    levels: dict[str, dict[str, float]] = defaultdict(lambda: defaultdict(float))
    for verdict in verdicts:
        packet = by_topic.get(str(verdict["topic"]))
        if packet is None:
            continue
        level = levels[str(packet["level"])]
        level["verdicts"] += 1
        level["specific"] += int(verdict["specific"])  # type: ignore[call-overload]
        level["accurate"] += int(verdict["accurate"])  # type: ignore[call-overload]
        level["accurate_names"] += int(verdict["accurate"]) >= 4  # type: ignore[call-overload]
        members = list(packet["members"])  # type: ignore[call-overload]
        level["members"] += len(members)
        level["misplaced"] += len(
            [m for m in verdict["misplaced"] if m in members]  # type: ignore[union-attr]
        )
    report: dict[str, object] = {}
    for name, level in sorted(levels.items()):
        count = level["verdicts"]
        report[name] = {
            "verdicts": int(count),
            "specific": round(level["specific"] / count, 3),
            "accurate": round(level["accurate"] / count, 3),
            "accurate_names": round(level["accurate_names"] / count, 4),
            "misplaced_members": round(level["misplaced"] / level["members"], 4)
            if level["members"]
            else None,
        }
    return report


def main(argv: Sequence[str] | None = None, query: Query | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("command", choices=["packets", "score"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--real", action="store_true")
    parser.add_argument("--mash", default="mash")
    arguments = parser.parse_args(argv)
    out: Path = arguments.out
    folder = out / "name-packets"
    if arguments.command == "packets":
        if arguments.real:
            import annotation_eval

            topics = from_history(query or annotation_eval.mash_query(arguments.mash))
        else:
            assigned = json.loads(
                (out / "assignments.json").read_text(encoding="utf-8")
            )
            topics = from_assignments(assigned)
        written = packets(topics)
        folder.mkdir(parents=True, exist_ok=True)
        for index, packet in enumerate(written):
            (folder / f"topic-{index:04d}.json").write_text(
                json.dumps(packet, indent=2) + "\n", encoding="utf-8"
            )
        print(f"{len(written)} packets in {folder}")
        return 0
    written = [
        json.loads(path.read_text(encoding="utf-8"))
        for path in sorted(folder.glob("*.json"))
    ]
    verdicts = [
        json.loads(path.read_text(encoding="utf-8"))
        for path in sorted((out / "name-verdicts").glob("*.json"))
    ]
    report = score(written, verdicts)
    (out / "name-report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
