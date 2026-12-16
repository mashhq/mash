#!/usr/bin/env python3
"""Planted ground truth for topics, in the manner of Clio's synthetic
check: invented chats whose topic phrases come from known subtopics of
known areas, grouped by the real pipeline, and recovery measured per level.

    plant   write DIR/phrases.json: chats, each about one planted subtopic,
            with two to four topic phrases worded as the annotator words
            them (now and then one from a neighbouring subtopic of the same
            area), and a fifth of the chats held out to arrive later
    score   read DIR/assignments.json, the topics the pipeline gave each
            phrase (written by mash-server's ignored test
            `topics::evaluation`), and write DIR/topic-report.json: per
            level, purity (the share of phrases in a topic whose most common
            planted label is theirs) and recall (per planted label, the share
            of its phrases in the one topic holding most of them, a phrase
            the build left in no topic counted as missed), against
            subtopics and areas; and for the held-out chats, how many of their
            phrases joined a topic without a rebuild and how many of those
            joined one of their own subtopic, for all of them and for the
            wordings the grouped chats never used; and for choice subjects,
            how spellings were merged, over pairs of spellings

Nothing here calls a model or reads a credential.
"""

from __future__ import annotations

import argparse
import json
import random
from collections import Counter, defaultdict
from collections.abc import Sequence
from pathlib import Path

from topic_planted_areas import AREAS, SUBJECTS


def plant(chats: int, seed: int) -> list[dict[str, object]]:
    """`chats` chats, each about one subtopic, with two to four of its
    phrases and now and then one of another subtopic in its area; a fifth
    are held out."""
    chosen = random.Random(seed)
    labels = [(area, sub) for area, subs in AREAS.items() for sub in subs]
    planted: list[dict[str, object]] = []
    for number in range(chats):
        area, subtopic = labels[chosen.randrange(len(labels))]
        held_out = chosen.random() < 0.2
        # Chats grouped first never use a subtopic's last two phrases, so
        # held-out chats bring wordings the topics have not seen.
        wordings = AREAS[area][subtopic] if held_out else AREAS[area][subtopic][:-2]
        phrases = chosen.sample(wordings, chosen.randint(2, 4))
        if chosen.random() < 0.2:
            others = [sub for sub in AREAS[area] if sub != subtopic]
            other = others[chosen.randrange(len(others))]
            phrases.append(chosen.choice(AREAS[area][other][:-2]))
        things = chosen.sample(sorted(SUBJECTS), chosen.randint(1, 3))
        planted.append(
            {
                "chat_id": f"planted-{number:04d}",
                "area": area,
                "subtopic": f"{area}/{subtopic}",
                "phrases": phrases,
                "subjects": [chosen.choice(SUBJECTS[thing]) for thing in things],
                "held_out": held_out,
            }
        )
    return planted


def subject_scores(assigned: dict[str, object]) -> dict[str, object]:
    """How spellings were merged, counted over pairs of distinct spellings:
    precision (of the pairs merged, those naming one planted thing), recall
    (of the pairs naming one thing, those merged), and the planted things
    merged together by mistake."""
    truth = {spelling: thing for thing, all in SUBJECTS.items() for spelling in all}
    merged_into: dict[str, str] = {}
    for row in assigned.get("subjects", []):  # type: ignore[union-attr]
        if row.get("subject_id"):
            merged_into[str(row["variant"])] = str(row["subject_id"])
    spellings = sorted(merged_into)
    pairs = Counter[str]()
    wrong: set[tuple[str, str]] = set()
    for index, first in enumerate(spellings):
        for second in spellings[index + 1 :]:
            same = truth[first] == truth[second]
            together = merged_into[first] == merged_into[second]
            pairs[f"{same}-{together}"] += 1
            if together and not same:
                wrong.add(tuple(sorted((truth[first], truth[second]))))  # type: ignore[arg-type]
    merged = pairs["True-True"] + pairs["False-True"]
    same = pairs["True-True"] + pairs["True-False"]
    subjects = set(merged_into.values())
    held = list(assigned.get("held_out_subjects", []))  # type: ignore[call-overload]
    joined = [row for row in held if row.get("joined")]
    return {
        "spellings": len(spellings),
        "things": len({truth[s] for s in spellings}),
        "subjects": len(subjects),
        "pair_precision": round(pairs["True-True"] / merged, 4) if merged else None,
        "pair_recall": round(pairs["True-True"] / same, 4) if same else None,
        "merged_by_mistake": sorted(" + ".join(pair) for pair in wrong),
        "held_out": {
            "mentions": len(held),
            "joined": len(joined),
            "joined_to_its_thing": sum(
                1
                for row in joined
                if any(
                    truth[str(row["variant"])] == truth[variant]
                    for variant, subject in merged_into.items()
                    if subject == row["joined"]
                )
            ),
        },
    }


def labels(planted: Sequence[dict[str, object]]) -> dict[str, tuple[str, str]]:
    """Each phrase's planted subtopic and area, by the phrase: a phrase
    belongs to the subtopic whose list holds it, whichever chat named it."""
    by_phrase: dict[str, tuple[str, str]] = {}
    for area, subtopics in AREAS.items():
        for subtopic, phrases in subtopics.items():
            for phrase in phrases:
                by_phrase[phrase] = (f"{area}/{subtopic}", area)
    return by_phrase


def purity_recall(
    pairs: Sequence[tuple[str, str]], left_out: Sequence[str] = ()
) -> dict[str, float | int]:
    """For (topic, label) pairs: purity, recall and how many topics and
    labels there were. `left_out` names the label of each phrase in no
    topic, which counts against its label's recall."""
    by_topic: dict[str, Counter[str]] = defaultdict(Counter)
    by_label: dict[str, Counter[str]] = defaultdict(Counter)
    for topic, label in pairs:
        by_topic[topic][label] += 1
        by_label[label][topic] += 1
    missed = Counter(left_out)
    total = len(pairs)
    if total == 0:
        return {"topics": 0, "labels": 0, "purity": 0.0, "recall": 0.0}
    purity = sum(max(counts.values()) for counts in by_topic.values()) / total
    recall = sum(
        max(counts.values()) / (sum(counts.values()) + missed[label])
        for label, counts in by_label.items()
    ) / len(by_label)
    return {
        "topics": len(by_topic),
        "labels": len(by_label),
        "purity": round(purity, 4),
        "recall": round(recall, 4),
    }


def score(
    planted: Sequence[dict[str, object]], assigned: dict[str, object]
) -> dict[str, object]:
    """Recovery per level against subtopics and areas, and joining."""
    truth = labels(planted)
    rows = list(assigned["phrases"])  # type: ignore[call-overload]
    levels = sorted({int(level) for row in rows for level in row["path"]})
    placed = {(str(row["chat_id"]), str(row["phrase"])) for row in rows}
    left_out = [
        truth[str(phrase)]
        for chat in planted
        if not chat.get("held_out")
        for phrase in chat["phrases"]  # type: ignore[attr-defined]
        if (str(chat["chat_id"]), str(phrase)) not in placed
    ]
    report: dict[str, object] = {
        "phrases": len(rows),
        "left_out": len(left_out),
        "levels": {},
    }
    for level in levels:
        pairs_sub, pairs_area = [], []
        for row in rows:
            topic = row["path"].get(str(level))
            if topic is None:
                continue
            subtopic, area = truth[row["phrase"]]
            pairs_sub.append((topic, subtopic))
            pairs_area.append((topic, area))
        report["levels"][str(level)] = {  # type: ignore[index]
            "subtopics": purity_recall(pairs_sub, [sub for sub, _ in left_out]),
            "areas": purity_recall(pairs_area, [area for _, area in left_out]),
        }
    held = list(assigned.get("held_out", []))  # type: ignore[call-overload]
    majority: dict[str, Counter[str]] = defaultdict(Counter)
    for row in rows:
        base = row["path"].get("0")
        if base is not None:
            majority[base][truth[row["phrase"]][0]] += 1
    report["subjects"] = subject_scores(assigned)
    seen = {row["phrase"] for row in rows}
    report["joining"] = {
        "all": joining(held, majority, truth),
        "new_wordings": joining(
            [row for row in held if row["phrase"] not in seen], majority, truth
        ),
    }
    return report


def joining(
    held: Sequence[dict[str, object]],
    majority: dict[str, Counter[str]],
    truth: dict[str, tuple[str, str]],
) -> dict[str, object]:
    """How many held-out phrases joined a base topic, and how many of those
    joined one whose most common planted subtopic is theirs."""
    joined = [row for row in held if row.get("joined")]
    right = sum(
        1
        for row in joined
        if majority[str(row["joined"])]
        and majority[str(row["joined"])].most_common(1)[0][0]
        == truth[str(row["phrase"])][0]
    )
    return {
        "phrases": len(held),
        "joined": len(joined),
        "join_rate": round(len(joined) / len(held), 4) if held else None,
        "joined_to_own_subtopic": round(right / len(joined), 4) if joined else None,
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("command", choices=["plant", "score"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--chats", type=int, default=400)
    parser.add_argument("--seed", type=int, default=374)
    arguments = parser.parse_args(argv)
    out: Path = arguments.out
    out.mkdir(parents=True, exist_ok=True)
    if arguments.command == "plant":
        planted = plant(arguments.chats, arguments.seed)
        (out / "phrases.json").write_text(
            json.dumps(planted, indent=1) + "\n", encoding="utf-8"
        )
        print(f"{len(planted)} planted chats in {out / 'phrases.json'}")
        return 0
    planted = json.loads((out / "phrases.json").read_text(encoding="utf-8"))
    assigned = json.loads((out / "assignments.json").read_text(encoding="utf-8"))
    report = score(planted, assigned)
    (out / "topic-report.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
