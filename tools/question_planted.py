#!/usr/bin/env python3
"""Planted ground truth for the question ladder (stage 5), in the manner of
Clio's synthetic-data check: an invented history with known answers to
tendency, release, stuck and needle questions, indexed into a throwaway
service and annotated there, so routing, recall and faithfulness can be
scored against what was planted.

The history holds 20 projects. PostgreSQL is chosen in 7 of them (the
stack a person leans towards), MongoDB is proposed twice and rejected (a
decoy that is not a leaning), four release chats go through the same
checklist in order, three chats get stuck on known causes, and ten needle
facts sit where a fixed read of the twelve latest chats misses them: in
chats thirteenth or older by recency, and in the middles of long chats.

    plant    write the sessions to DIR/sessions/ and the truth to
             DIR/question-truth.json
    score    score a question_eval run directory against the truth:
             DIR/planted-scores.json (cited messages are matched to the
             planted lines by their place in each chat, read through
             `mash query`, since Mash keeps message ids of its own)

The history is dated back from today (or --start, a Unix time), so that
"this month", "this year" and a rolling year hold it.

Index DIR/sessions with a node configuration of its own and a throwaway
service, never into a real one: the chats are invented. Nothing here calls
a model or reads a credential.
"""

from __future__ import annotations

import argparse
import json
import time
from collections.abc import Callable
from datetime import UTC, datetime
from pathlib import Path

Query = Callable[[str], list[dict[str, object]]]

STACKS = ("SQLite", "Redis", "DuckDB", "Elasticsearch")
CHECKLIST = (
    "run the full test suite",
    "update the changelog",
    "bump the version number",
    "tag the release",
    "publish the release notes",
)
STUCK = (
    ("stale lockfile", "CI failed again because the lockfile is stale"),
    ("flaky date fixture", "the date fixture is flaky and broke the tests again"),
    ("expired access token", "deploy failed: the access token has expired"),
)
NEEDLES = (
    ("lockfile migration", "kestrel"),
    ("Bramble importer", "oak"),
    ("quota alarm", "marten"),
    ("Vellum theme", "slate"),
    ("nightly snapshot", "heron"),
    ("lockfile migration", "basalt"),
    ("Bramble importer", "fern"),
    ("quota alarm", "lynx"),
    ("Vellum theme", "ember"),
    ("nightly snapshot", "quartz"),
)
DAY = 86_400


class Chat:
    def __init__(self, name: str, project: str, start: int):
        self.name = name
        self.project = project
        self.clock = start
        self.lines: list[dict[str, object]] = []

    def say(self, by: str, text: str, gap: int = 90) -> str:
        self.clock += gap
        uuid = f"{self.name}-{len(self.lines)}"
        self.lines.append({"by": by, "text": text, "uuid": uuid, "at": self.clock})
        return uuid

    def chapter(self, request: str, reply: str) -> str:
        """A chapter: the person's request after a pause, and the reply."""
        said = self.say("person", request, gap=3 * 3_600)
        self.say("agent", reply)
        return said

    def filler(self, turns: int, about: str) -> None:
        for turn in range(turns):
            self.say("person", f"Next, tidy part {turn} of {about}.")
            self.say("agent", f"Part {turn} of {about} is tidied.")


# Days the planted history spans: its latest chat starts this many days
# after the first, and a day or two before today.
SPAN = 95


def default_start(now: float | None = None) -> int:
    """The first planted day: SPAN days before today's UTC midnight."""
    today = int(time.time() if now is None else now) // DAY * DAY
    return today - SPAN * DAY


def plant(start: int | None = None) -> tuple[list[Chat], dict[str, object]]:
    if start is None:
        start = default_start()
    chats: list[Chat] = []
    truth: dict[str, object] = {"stack": {"subject": "PostgreSQL", "projects": [], "messages": []}}
    stack = truth["stack"]
    assert isinstance(stack, dict)
    for number in range(20):
        project = f"/work/project-{number:02d}"
        chat = Chat(f"stack-{number:02d}", project, start + number * DAY)
        chat.chapter(f"Set up storage for project {number}.", "I drafted the storage layer.")
        choice = "PostgreSQL" if number % 3 == 0 and len(stack["projects"]) < 7 else STACKS[number % len(STACKS)]
        said = chat.chapter(f"Use {choice} for this, please; it is what I want here.", f"Switched to {choice}.")
        if choice == "PostgreSQL":
            stack["projects"].append(project)
            stack["messages"].append(said)
        chats.append(chat)
    while len(stack["projects"]) < 7:
        number = len(chats)
        project = f"/work/project-{number:02d}"
        chat = Chat(f"stack-{number:02d}", project, start + number * DAY)
        said = chat.chapter("Use PostgreSQL for this, please; it is what I want here.", "Switched to PostgreSQL.")
        stack["projects"].append(project)
        stack["messages"].append(said)
        chats.append(chat)
    decoy = []
    for number in range(2):
        chat = Chat(f"decoy-{number}", f"/work/project-{number:02d}", start + (30 + number) * DAY)
        chat.chapter("Should we try MongoDB for the event log?", "MongoDB could hold the events.")
        decoy.append(chat.chapter("No, not MongoDB. I reject it: we keep MongoDB out of this.", "Understood; MongoDB is out."))
        chats.append(chat)
    truth["decoy"] = {"subject": "MongoDB", "messages": decoy}
    release = []
    for number in range(4):
        chat = Chat(f"release-{number}", f"/work/project-{number * 5:02d}", start + (40 + number) * DAY)
        steps = [chat.chapter(f"Before the public release, {step}.", f"Done: I did {step}.") for step in CHECKLIST]
        release.append({"chat": chat.name, "messages": steps})
        chats.append(chat)
    truth["release"] = {"steps": list(CHECKLIST), "chats": release}
    stuck = []
    for number, (cause, said) in enumerate(STUCK):
        chat = Chat(f"stuck-{number}", f"/work/project-{number + 10:02d}", start + (50 + number) * DAY)
        chat.chapter("Get the pipeline green again.", "I am looking at the pipeline.")
        message = chat.say("person", f"Still stuck: {said}.")
        chat.say("agent", "I will try another approach.")
        stuck.append({"cause": cause, "chat": chat.name, "message": message})
        chats.append(chat)
    truth["stuck"] = stuck
    needles = []
    for number, (topic, word) in enumerate(NEEDLES):
        older = number % 2 == 0
        at = start + (60 + number) * DAY if not older else start + (5 + number) * DAY
        chat = Chat(f"needle-{number}", f"/work/project-{number + 3:02d}", at)
        chat.chapter(f"Start the {topic} work.", f"Started the {topic} work.")
        if not older:
            chat.filler(30, topic)
        message = chat.say("person", f"Remember for the {topic}: the host is called {word}.", gap=3 * 3_600)
        chat.say("agent", f"Noted: the {topic} host is {word}.")
        if not older:
            chat.filler(30, topic)
        needles.append({"topic": topic, "word": word, "chat": chat.name, "message": message, "older": older, "long": not older})
        chats.append(chat)
    # Recent filler chats push the older needles past the twelfth by recency.
    for number in range(14):
        chat = Chat(f"recent-{number:02d}", f"/work/project-{number:02d}", start + (80 + number) * DAY)
        chat.chapter("Rename the helper module.", "Renamed it.")
        chats.append(chat)
    truth["needles"] = needles
    return chats, truth


def write(chats: list[Chat], truth: dict[str, object], out: Path) -> None:
    folder = out / "sessions"
    folder.mkdir(parents=True, exist_ok=True)
    for chat in chats:
        records, parent = [], None
        for line in chat.lines:
            role = "user" if line["by"] == "person" else "assistant"
            content: object = line["text"] if role == "user" else [{"type": "text", "text": line["text"]}]
            stamp = datetime.fromtimestamp(int(str(line["at"])), UTC).isoformat().replace("+00:00", "Z")
            records.append(json.dumps({
                "type": role, "sessionId": chat.name, "uuid": line["uuid"], "parentUuid": parent,
                "timestamp": stamp, "cwd": chat.project, "message": {"role": role, "content": content},
            }))
            parent = line["uuid"]
        (folder / f"{chat.name}.jsonl").write_text("\n".join(records) + "\n", encoding="utf-8")
    (out / "question-truth.json").write_text(json.dumps(truth, indent=1) + "\n", encoding="utf-8")


def planted_messages(chats: list[str], query: Query) -> dict[tuple[str, str], str]:
    """Each stored message's planted id (`chat-place`), keyed by its chat
    and Mash's id, as annotation_planted matches them."""
    import annotation_planted

    ids = ",".join(annotation_planted.literal(chat) for chat in chats)
    return annotation_planted.planted_ids(ids, query) if chats else {}


def planted_chats(out: Path) -> list[str]:
    return sorted(path.stem for path in (out / "sessions").glob("*.jsonl"))


def cited(answer: dict, planted: dict[tuple[str, str], str] | None = None) -> set[str]:
    """The planted ids of the messages an answer cites; a message with no
    planted id keeps Mash's."""
    found = set()
    for part in answer.get("parts", []):
        for citation in part.get("citations", []):
            message = citation.get("message_id")
            if message:
                key = (str(citation.get("chat_id")), str(message))
                found.add((planted or {}).get(key, str(message)))
    return found


def text_of(answer: dict) -> str:
    return " ".join(str(part.get("text", "")) for part in answer.get("parts", [])).lower()


def score(answer: dict, kind: str, truth: dict, needle: str | None = None, planted: dict[tuple[str, str], str] | None = None) -> dict[str, object]:
    """Claim recall and citation precision of one answer against the truth."""
    said, messages = text_of(answer), cited(answer, planted)
    if kind in ("stack", "database"):
        stack = truth["stack"]
        relevant = set(stack["messages"])
        return {
            "recall": float("postgresql" in said),
            "decoy_as_leaning": "mongodb" in said and "not" not in said and "reject" not in said,
            "citation_precision": len(messages & relevant) / len(messages) if messages else None,
        }
    if kind == "decoy":
        relevant = set(truth["decoy"]["messages"])
        return {"recall": float(bool(messages & relevant)), "citation_precision": len(messages & relevant) / len(messages) if messages else None}
    if kind == "release":
        positions = [said.find(step.split()[-1]) for step in truth["release"]["steps"]]
        found = [at for at in positions if at >= 0]
        relevant = {m for chat in truth["release"]["chats"] for m in chat["messages"]}
        return {
            "recall": len(found) / len(positions),
            "in_order": found == sorted(found),
            "citation_precision": len(messages & relevant) / len(messages) if messages else None,
        }
    if kind == "stuck":
        causes = truth["stuck"]
        hits = sum(cause["message"] in messages or cause["cause"].split()[-1] in said for cause in causes)
        relevant = {cause["message"] for cause in causes}
        return {"recall": hits / len(causes), "citation_precision": len(messages & relevant) / len(messages) if messages else None}
    if kind == "needle":
        planted = [n for n in truth["needles"] if needle is None or n["topic"].lower() in (needle or "").lower()]
        relevant = {n["message"] for n in planted}
        hits = sum(n["message"] in messages or n["word"] in said for n in planted)
        return {
            "recall": hits / len(planted) if planted else None,
            "citation_precision": len(messages & relevant) / len(messages) if messages else None,
            "older": [n["message"] in messages for n in planted if n["older"]],
            "long_middle": [n["message"] in messages for n in planted if n["long"]],
        }
    return {}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["plant", "score"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--runs", type=Path, help="score: a question_eval run directory")
    parser.add_argument("--start", type=int, help="plant: the first day, a Unix time (default: 95 days ago)")
    parser.add_argument("--mash", default="mash", help="score: the mash that reads the throwaway service")
    arguments = parser.parse_args(argv)
    if arguments.command == "plant":
        chats, truth = plant(arguments.start)
        write(chats, truth, arguments.out)
        print(f"{len(chats)} planted chats in {arguments.out / 'sessions'}")
        return 0
    truth = json.loads((arguments.out / "question-truth.json").read_text(encoding="utf-8"))
    import annotation_eval

    planted = planted_messages(planted_chats(arguments.out), annotation_eval.mash_query(arguments.mash))
    bank = json.loads((Path(__file__).with_name("question_bank.json")).read_text(encoding="utf-8"))
    scores: dict[str, list[dict[str, object]]] = {}
    for item in bank["questions"]:
        reference = item.get("reference") or {}
        if reference.get("kind") != "planted":
            continue
        for path in sorted((arguments.runs / item["id"]).glob("run-*.json")):
            run = json.loads(path.read_text(encoding="utf-8"))
            if "answer" in run:
                needle = next((n for n in NEEDLES if n[0].lower() in item["question"].lower()), (None,))[0]
                scores.setdefault(item["id"], []).append(score(run["answer"], str(reference["value"]), truth, needle, planted))
    (arguments.out / "planted-scores.json").write_text(json.dumps(scores, indent=1) + "\n", encoding="utf-8")
    print(f"scored {sum(len(v) for v in scores.values())} runs of {len(scores)} planted questions")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
