"""Judge packets for the chat annotator, and the scores read from verdicts.

The annotator writes in two layers: a note for each chapter (summary
sentences, friction moments and the person's choices, each citing a
message), then the chat's claims over those notes (goal, outcome and topic
phrases cite note sentences; friction and choices are note items). A packet
holds one chat's dialogue (the person's lines whole, the agent's cut short
and, in a very long chat, only those nearest a cited message), every cited
message in full, the chapter notes (`notes`), the chat's claims (`claims`)
and its summary's sentences (`summary`), each with the note items it rests
on in `sources`; an outcome cited at a line of the chat's ending names that
line's message as `line`. What judges are told and return is in
`annotation_verdicts`. A judge
returns one verdict per packet: each note item checked against its cited
message, each claim checked against the note items it cites (and through
them the chat), a topic also for being specific; and what important goal,
outcome, friction or choice the annotation missed. Several judges may grade
the same packet; each verdict names its judge.
"""

from __future__ import annotations

import json
from collections import Counter, defaultdict
from pathlib import Path

from annotation_verdicts import (
    FACETS,
    GOALS,
    INSTRUCTIONS,
    ITEM_KINDS,
    OUTCOMES,
    VERDICT_SCHEMA,
)


def packet_name(index: int) -> str:
    return f"chat-{index:04d}"


def speaker(line: dict[str, object]) -> str:
    if line.get("role") == "assistant":
        return "agent"
    return "person" if line.get("origin") == "person" else "prompt"


def clip(text: str, limit: int) -> str:
    return text if len(text) <= limit else text[:limit] + "…"


def dialogue(
    lines: list[dict[str, object]], cited: set[str], budget: int, line_limit: int
) -> list[dict[str, object]]:
    """The chat's lines for a judge: the person's whole, the agent's cut
    short; over budget, the agent lines farthest from any citation go first."""
    shown = []
    for index, line in enumerate(lines):
        by = speaker(line)
        text = str(line.get("dialogue_text") or "")
        limit = len(text) if by == "person" else line_limit
        shown.append(
            {"index": index, "id": line["id"], "by": by, "text": clip(text, limit)}
        )
    positions = [entry["index"] for entry in shown if entry["id"] in cited]
    total = sum(len(str(entry["text"])) for entry in shown)
    if total > budget:

        def distance(entry: dict[str, object]) -> int:
            index = int(str(entry["index"]))
            return min((abs(index - position) for position in positions), default=index)

        for entry in sorted(
            (entry for entry in shown if entry["by"] == "agent"),
            key=distance,
            reverse=True,
        ):
            if total <= budget:
                break
            total -= len(str(entry["text"]))
            entry["text"] = None
    return [
        {key: entry[key] for key in ("id", "by", "text")}
        for entry in shown
        if entry["text"] is not None
    ]


def with_lines(
    claims: list[dict[str, object]], notes: list[dict[str, object]]
) -> list[dict[str, object]]:
    """The claims, each outcome that cites a line of the chat's ending
    directly (a message none of its sources cites) with that message as
    `line`, so a judge reads it beside the sources."""
    cited_by = {str(item["item"]): str(item.get("message_id")) for item in notes}
    shown = []
    for claim in claims:
        sources = [str(source) for source in claim.get("sources") or []]
        message = str(claim.get("message_id"))
        if claim.get("facet") == "outcome" and message not in {
            cited_by.get(source) for source in sources
        }:
            claim = {**claim, "line": message}
        shown.append(claim)
    return shown


def write_packets(
    collected: dict[str, object],
    out: Path,
    budget: int,
    line_limit: int,
    version: int | None = None,
) -> int:
    """One packet per chat whose annotation is current and, when `version`
    is given, of that annotator version; the instructions and the schema."""
    chats = collected["chats"]
    assert isinstance(chats, list)
    count = 0
    for index, chat in enumerate(chats):
        annotation = chat.get("annotation")
        if not annotation or annotation.get("state") != "current":
            continue
        if (
            version is not None
            and int(str(annotation.get("annotator_version"))) != version
        ):
            continue
        notes = chat.get("notes") or []
        claims = with_lines(annotation["facts"], notes)
        summary = chat.get("summary") or []
        cited = {str(claim["message_id"]) for claim in claims} | {
            str(item["message_id"]) for item in notes if item.get("message_id")
        }
        lines = chat["dialogue"]
        packet = {
            "packet": packet_name(index),
            "agent": chat.get("agent"),
            "stratum": chat.get("stratum"),
            "goal_categories": GOALS,
            "outcome_values": OUTCOMES,
            "notes": notes,
            "summary": summary,
            "claims": claims,
            "cited": [
                {
                    "id": line["id"],
                    "by": speaker(line),
                    "text": line.get("dialogue_text"),
                }
                for line in lines
                if line["id"] in cited
            ],
            "dialogue": dialogue(lines, cited, budget, line_limit),
        }
        path = out / "packets" / f"{packet_name(index)}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            json.dumps(packet, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        count += 1
    (out / "verdicts").mkdir(parents=True, exist_ok=True)
    (out / "judge-instructions.md").write_text(INSTRUCTIONS, encoding="utf-8")
    (out / "verdict.schema.json").write_text(
        json.dumps(VERDICT_SCHEMA, indent=2) + "\n", encoding="utf-8"
    )
    return count


def correct(verdict: dict[str, object]) -> bool:
    return (
        verdict["supported"] is True
        and verdict["citation"] == "right"
        and verdict.get("category_right") is not False
        and verdict.get("specific") is not False
        and verdict.get("sources_support") in (None, "right")
    )


def ratio(part: int, whole: int) -> float | None:
    return round(part / whole, 4) if whole else None


def score(collected: dict[str, object], verdicts: Path) -> dict[str, object]:
    """Per-facet precision and citation accuracy, misses per chat, failure
    kinds, agreement between judges and with their own goal and outcome, and
    the annotator's coverage and spend."""
    chats = collected["chats"]
    assert isinstance(chats, list)
    by_packet = {packet_name(index): chat for index, chat in enumerate(chats)}
    judged = Counter[str]()
    right = Counter[str]()
    supported = Counter[str]()
    cited_right = Counter[str]()
    missing = Counter[str]()
    failures: dict[str, Counter[str]] = defaultdict(Counter)
    strata: dict[str, Counter[str]] = defaultdict(Counter)
    agreement = Counter[str]()
    labels = Counter[str]()
    votes: dict[tuple[str, int], list[bool]] = defaultdict(list)
    packets: set[str] = set()
    summary_judged = 0
    summary_right = 0
    items_judged = Counter[str]()
    items_right = Counter[str]()
    sources_right = Counter[str]()
    for path in sorted(verdicts.glob("*.json")):
        verdict = json.loads(path.read_text(encoding="utf-8"))
        chat = by_packet.get(str(verdict["packet"]))
        if chat is None or not chat.get("annotation"):
            continue
        packets.add(str(verdict["packet"]))
        facts = {int(fact["ordinal"]): fact for fact in chat["annotation"]["facts"]}
        kinds = {
            str(item["item"]): str(item["kind"]) for item in chat.get("notes") or []
        }
        sentences = {int(row["ordinal"]) for row in chat.get("summary") or []}
        for item in verdict.get("summary") or []:
            if int(item["ordinal"]) not in sentences:
                continue
            summary_judged += 1
            summary_right += (
                item["supported"] is True and item["sources_support"] == "right"
            )
        for item in verdict.get("notes") or []:
            kind = kinds.get(str(item["item"]))
            if kind is None:
                continue
            items_judged[kind] += 1
            items_right[kind] += (
                item["supported"] is True and item["citation"] == "right"
            )
        for item in verdict["claims"]:
            fact = facts.get(int(item["ordinal"]))
            if fact is None:
                continue
            facet = str(fact["facet"])
            ok = correct(item)
            judged[facet] += 1
            right[facet] += ok
            supported[facet] += item["supported"] is True
            cited_right[facet] += item["citation"] == "right"
            sources_right[facet] += item.get("sources_support") == "right"
            strata[str(chat.get("stratum"))]["judged"] += 1
            strata[str(chat.get("stratum"))]["right"] += ok
            if not ok:
                failures[facet][str(item.get("failure") or "other")] += 1
            votes[(str(verdict["packet"]), int(item["ordinal"]))].append(ok)
        for item in verdict["missing"]:
            missing[str(item["facet"])] += 1
        own = {
            str(fact["facet"]): str(fact["value"])
            for fact in facts.values()
            if fact["facet"] in ("goal", "outcome")
        }
        for facet, key in (("goal", "goal_category"), ("outcome", "outcome_value")):
            if facet in own:
                labels[facet] += 1
                agreement[facet] += own[facet] == verdict.get(key)
    split = [answers for answers in votes.values() if len(answers) > 1]
    states = Counter(
        str(chat["annotation"]["state"]) if chat.get("annotation") else "missing"
        for chat in chats
    )
    runs = collected.get("runs") or []
    assert isinstance(runs, list)
    spend = {
        key: sum(int(run.get(key) or 0) for run in runs)
        for key in (
            "estimated_input_tokens",
            "estimated_output_tokens",
            "input_tokens",
            "output_tokens",
        )
    }
    return {
        "chats": len(chats),
        "judged_chats": len(packets),
        "annotation_states": dict(states),
        "facets": {
            facet: {
                "claims_judged": judged[facet],
                "precision": ratio(right[facet], judged[facet]),
                "supported": ratio(supported[facet], judged[facet]),
                "citation_right": ratio(cited_right[facet], judged[facet]),
                "sources_right": ratio(sources_right[facet], judged[facet]),
                "missed_per_judged_chat": ratio(missing[facet], len(packets)),
                "failures": dict(failures[facet].most_common()),
            }
            for facet in FACETS
        },
        "notes": {
            kind: {
                "items_judged": items_judged[kind],
                "precision": ratio(items_right[kind], items_judged[kind]),
            }
            for kind in ITEM_KINDS
        },
        "summary": {
            "sentences_judged": summary_judged,
            "precision": ratio(summary_right, summary_judged),
        },
        "label_agreement": {
            facet: ratio(agreement[facet], labels[facet])
            for facet in ("goal", "outcome")
        },
        "judge_agreement": ratio(
            sum(len(set(answers)) == 1 for answers in split), len(split)
        ),
        "strata": {
            name: ratio(counts["right"], counts["judged"])
            for name, counts in sorted(strata.items())
        },
        "tokens": spend,
    }


def summary(report: dict[str, object]) -> str:
    lines = [
        f"{report['judged_chats']} of {report['chats']} chats judged; states {report['annotation_states']}"
    ]
    facets = report["facets"]
    assert isinstance(facets, dict)
    for facet, numbers in facets.items():
        lines.append(
            f"{facet:9} precision {numbers['precision']}  supported {numbers['supported']}"
            f"  citation {numbers['citation_right']}  missed/chat {numbers['missed_per_judged_chat']}"
            f"  failures {numbers['failures']}"
        )
    notes = report.get("notes") or {}
    assert isinstance(notes, dict)
    for kind, numbers in notes.items():
        lines.append(
            f"note {kind:9} precision {numbers['precision']}  judged {numbers['items_judged']}"
        )
    summary_numbers = report.get("summary") or {}
    assert isinstance(summary_numbers, dict)
    lines.append(
        f"summary   precision {summary_numbers.get('precision')}"
        f"  judged {summary_numbers.get('sentences_judged')}"
    )
    lines.append(
        f"label agreement {report['label_agreement']}; judge agreement {report['judge_agreement']}"
    )
    lines.append(f"tokens {report['tokens']}")
    return "\n".join(lines)
