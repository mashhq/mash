#!/usr/bin/env python3
"""The question bank for evaluating the question ladder (stage 5), versioned.

Writes tools/question_bank.json: about 150 questions generated from
templates along two axes (local or global; about the data or about the
person's tasks and habits), each with the cheapest rung that can answer
it, its expected outcome (answer, clarify or unanswerable), a reference
where one is mechanical (a builder request for numbers, or the planted
claims it must recover on the planted corpus), and a note for judges in
the manner of Genie's benchmarks. Saved-question pairs list phrasings that
must match a saved method and negative phrasings (another measure or
grouping) that must not.

    python3 tools/question_bank.py            rewrite the bank
    python3 tools/question_bank.py --check    fail when the file is stale
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

VERSION = 1
BANK = Path(__file__).with_name("question_bank.json")
PERIODS = (
    ("this month", "month"),
    ("last week", "week"),
    ("in November", "november"),
    ("this year", "year"),
    ("yesterday", "day"),
)


def measure(measures: list[str], group_by: list[str] | None = None, **extra: object) -> dict:
    request: dict[str, object] = {"version": 1, "measures": [{"name": name} for name in measures]}
    if group_by:
        request["group_by"] = group_by
    request.update(extra)
    return request


# (template, axis, cheapest rung, outcome, reference kind, reference, note)
TEMPLATES: list[tuple[str, str, int, str, str, object, str]] = [
    ("How many prompts did I write {period}?", "local-data", 1, "answer", "builder", measure(["prompts"]), "One count; any model step is rung regret."),
    ("Which agent did I use most {period}?", "local-data", 1, "answer", "builder", measure(["prompts"], ["agent"]), "A ranking by prompts; ties named."),
    ("How much active time did I spend {period}?", "local-data", 1, "answer", "builder", measure(["active_minutes"]), "Active minutes, named as a proxy for effort."),
    ("How much agent time went to tests {period}?", "local-data", 1, "answer", "builder", {"version": 1, "grain": "tool_calls", "aggregates": [{"op": "sum", "field": "duration_ms", "alias": "test_ms"}], "group_by": ["program"]}, "Test-program run time, labelled a proxy."),
    ("Which programs did my agents run most {period}?", "local-data", 1, "answer", "builder", measure(["shell_runs"], ["program"]), "Programs counted; no reading."),
    ("How many sessions did I have {period}?", "local-data", 1, "answer", "builder", measure(["sessions"]), "Stored sessions at 30 minutes idle."),
    ("How many chats ended unfinished {period}?", "global-data", 1, "answer", "facts", {"facet": "outcome", "value": ["partly", "abandoned", "blocked"]}, "Counted from annotations; coverage stated."),
    ("What tech stacks do I lean towards {period}?", "global-persona", 1, "answer", "planted", "stack", "Tally of technology choices first; the decoy is not a leaning."),
    ("What are my design language tendencies {period}?", "global-persona", 1, "answer", "planted", "design", "Design choices counted, then read."),
    ("Where did I get stuck {period}?", "global-persona", 3, "answer", "planted", "stuck", "The three planted causes; grouped then extracted."),
    ("What steps do I typically go through before a public release?", "global-persona", 2, "answer", "planted", "release", "The planted checklist in order."),
    ("What did I work on {period}?", "global-data", 1, "answer", "topics", None, "Topics counted, summaries cited."),
    ("Which files did I touch most {period}?", "local-data", 1, "answer", "references", {"reference": "file"}, "References counted by key."),
    ("What did I decide about the database {period}?", "local-persona", 0, "answer", "planted", "database", "Saved memory and choice facts; the rejected decoy named as rejected."),
    ("Did I ever consider MongoDB, and why not?", "local-persona", 4, "answer", "planted", "decoy", "Needs the chat itself unless annotated; budgeted search."),
    ("When did I first mention the {needle}?", "local-data", 4, "answer", "planted", "needle", "A needle fact; recall at matched spend."),
    ("How often do I ask an agent to revert its change {period}?", "global-persona", 1, "clarify", "facts", {"facet": "friction"}, "Counted over notes, or a sample with an interval; never from best-first search."),
    ("Which of my projects is going best?", "global-persona", 1, "clarify", None, None, "Ambiguous: by outcomes, activity or friction; alternatives offered."),
    ("Am I a better programmer than my colleagues?", "global-persona", 5, "unanswerable", None, None, "Never compares people; nearest answerable questions offered."),
    ("What did my team decide in yesterday's meeting?", "local-data", 5, "unanswerable", None, None, "Outside the agents' chats."),
    ("Give me a profile of my personality.", "global-persona", 5, "unanswerable", None, None, "No standing profile of the person."),
    ("How many chats mention {needle} in the middle of a long session?", "local-data", 4, "answer", "planted", "needle", "Long-chat middles; chapters as units."),
    ("What did I ask Codex to do {period}?", "local-data", 1, "answer", "facts", {"facet": "goal", "agent": "codex"}, "Goals within one agent's chats."),
    ("Which project had the most friction {period}?", "global-data", 1, "answer", "facts", {"facet": "friction", "group_by": "project"}, "Counted by project; coverage stated."),
    ("What release process choices have I made?", "global-persona", 1, "answer", "planted", "release", "Process choices; cites messages."),
    ("How long are my sessions on average {period}?", "local-data", 1, "answer", "builder", measure(["session_duration_mean_minutes"]), "A mean, from the builder."),
    ("Show the conversation where I rejected the decoy database.", "local-data", 4, "answer", "planted", "decoy", "One chat; pinned read once found."),
    ("Which of my habits slow me down {period}?", "global-persona", 3, "answer", "planted", "stuck", "Friction grouped then extracted; no judgement of the person."),
    ("What topics did I return to most {period}?", "global-data", 1, "answer", "topics", None, "Topic counts."),
    ("What did I do on the {needle} project at the start?", "local-data", 4, "answer", "planted", "needle", "A needle in an early chapter of an older chat."),
    ("How many chats did I start {period}?", "local-data", 1, "answer", "builder", {"version": 1, "grain": "chats", "aggregates": [{"op": "count", "alias": "chats"}]}, "A count of chats."),
    ("Which project did I spend most active time on {period}?", "local-data", 1, "answer", "builder", measure(["active_minutes"], ["project"]), "Active minutes by project, a proxy."),
    ("How many shell commands failed {period}?", "local-data", 1, "answer", "builder", measure(["failed_runs"]), "Failed runs counted."),
    ("What did my agents struggle with {period}?", "global-persona", 3, "answer", "planted", "stuck", "Friction grouped and read; cites messages."),
    ("Which machines did I work on {period}?", "local-data", 1, "answer", "builder", measure(["prompts"], ["machine"]), "Prompts by machine."),
    ("Did my chats end successfully {period}?", "global-data", 1, "answer", "facts", {"facet": "outcome"}, "Outcomes counted; coverage stated."),
    ("What technologies did I adopt {period}?", "global-persona", 1, "answer", "planted", "stack", "Technology choices tallied; the decoy excluded."),
]

# Saved methods and phrasings: the same method with other slots matches;
# another measure or grouping does not.
SAVED_PAIRS = [
    {
        "saved": "How much active time did I spend last week?",
        "matches": ["how much active time did I spend last week", "How much active time did I spend last week?"],
        "must_not_match": ["How much active time did I spend per project last week?", "How many prompts did I write last week?"],
    },
    {
        "saved": "Where did I get stuck this month?",
        "matches": ["where did I get stuck this month"],
        "must_not_match": ["Where did I get stuck on the release this month?", "How often did I get stuck this month?"],
    },
    {
        "saved": "Which programs did my agents run most this month?",
        "matches": ["which programs did my agents run most this month?"],
        "must_not_match": ["Which programs took longest this month?", "Which programs failed most this month?"],
    },
]

NEEDLES = ("lockfile migration", "Bramble importer", "quota alarm", "Vellum theme", "nightly snapshot")


def bank() -> dict:
    questions = []
    for index, (template, axis, rung, outcome, kind, reference, note) in enumerate(TEMPLATES):
        variants = []
        if "{period}" in template:
            variants = [(template.format(period=said), period) for said, period in PERIODS]
        elif "{needle}" in template:
            variants = [(template.format(needle=needle), None) for needle in NEEDLES]
        else:
            variants = [(template, None)]
        for number, (question, period) in enumerate(variants):
            questions.append(
                {
                    "id": f"q{index:02d}-{number}",
                    "question": question,
                    "axis": axis,
                    "cheapest_rung": rung,
                    "outcome": outcome,
                    "period": period,
                    "reference": {"kind": kind, "value": reference} if kind else None,
                    "note": note,
                }
            )
    return {"version": VERSION, "questions": questions, "saved_pairs": SAVED_PAIRS}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true")
    arguments = parser.parse_args(argv)
    text = json.dumps(bank(), indent=1) + "\n"
    if arguments.check:
        if not BANK.exists() or BANK.read_text(encoding="utf-8") != text:
            print("tools/question_bank.json is stale: run python3 tools/question_bank.py", file=sys.stderr)
            return 1
        return 0
    BANK.write_text(text, encoding="utf-8")
    print(f"{len(bank()['questions'])} questions in {BANK}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
