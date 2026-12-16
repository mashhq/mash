#!/usr/bin/env python3
"""Evaluate the chat annotator with independent judges, without labelling.

The annotator is not judged by the person: a sample of chats, stratified by
agent and length, is annotated by the service like any run, and judges (other
agents, run by whoever evaluates) grade every claim against the chat itself.
This script does everything but the annotating and the judging:

    sample    list the chats Mash holds (through `mash query`) and draw a
              stratified sample: DIR/sample.json
    request   write the dashboard request that estimates or starts a run
              over the sample: DIR/request.json
    collect   read the sample's latest annotations at the current annotator
              version, the runs that wrote them and each chat's dialogue
              (through `mash query`): DIR/collected.json. A chat whose
              latest annotation is of an older version counts as not
              annotated, and is named with that version.
    packets   write one judge packet per chat, the instructions and the
              verdict schema: DIR/packets/, DIR/judge-instructions.md
    score     read the judges' verdicts from DIR/verdicts/ and report
              per-facet precision, what was missed and the kinds of failure:
              DIR/report.json

Nothing here calls a model or reads a credential. `mash` reads history the
way every reader of it does, masked by the service.
"""

from __future__ import annotations

import argparse
import json
import random
import re
import subprocess
import sys
from collections import defaultdict
from collections.abc import Callable, Sequence
from pathlib import Path

import annotation_judging

# Messages that make a chat short, medium or long.
LENGTHS = ((50, "short"), (300, "medium"), (None, "long"))
# Characters of a chat's dialogue a packet carries at most.
PACKET_CHARACTERS = 150_000
# Characters of one dialogue line in a packet.
LINE_CHARACTERS = 2_000

Query = Callable[[str], list[dict[str, object]]]

# Where the annotator's version is declared: `writer::VERSION`.
WRITER = (
    Path(__file__).resolve().parent.parent
    / "crates/mash-server/src/annotations/writer.rs"
)
VERSION_DECLARATION = re.compile(r"pub\(crate\) const VERSION: u32 = (\d+);")


def annotator_version(source: Path = WRITER) -> int:
    """The annotator's current version, as the service declares it."""
    found = VERSION_DECLARATION.search(source.read_text(encoding="utf-8"))
    if found is None:
        raise ValueError(f"no annotator version declared in {source}")
    return int(found.group(1))


def mash_query(mash: str) -> Query:
    """Run one SQL query through `mash query` and return its rows by name."""

    def run(sql: str) -> list[dict[str, object]]:
        done = subprocess.run(
            [
                mash,
                "query",
                "--json",
                "--sql",
                sql,
                "--limit",
                "100000",
                "--timeout-seconds",
                "120",
            ],
            check=True,
            capture_output=True,
            text=True,
        )
        answer = json.loads(done.stdout)
        names = [column["name"] for column in answer["columns"]]
        return [dict(zip(names, row, strict=True)) for row in answer["rows"]]

    return run


def literal(text: str) -> str:
    """A SQL string literal."""
    return "'" + text.replace("'", "''") + "'"


def length_band(messages: int) -> str:
    for most, name in LENGTHS:
        if most is None or messages < most:
            return name
    return "long"


CHATS_SQL = """
SELECT c.node, c.id AS chat_id, c.agent, count(m.id) AS messages,
       count(m.id) FILTER (WHERE m.role = 'user' AND m.origin = 'person' AND m.has_dialogue) AS person
FROM chats c JOIN messages m ON (m.source_id, m.chat_id) = (c.source_id, c.id)
WHERE NOT c.is_subagent
GROUP BY c.node, c.id, c.agent
"""


def sample(
    rows: Sequence[dict[str, object]], size: int, seed: int
) -> list[dict[str, object]]:
    """Draw `size` chats the person spoke in, in proportion to each agent and
    length stratum, every stratum getting at least one when it can."""
    strata: dict[tuple[str, str], list[dict[str, object]]] = defaultdict(list)
    for row in rows:
        if int(str(row["person"])) == 0:
            continue
        band = length_band(int(str(row["messages"])))
        strata[(str(row["agent"]), band)].append(
            {**row, "stratum": f"{row['agent']}/{band}"}
        )
    total = sum(len(chats) for chats in strata.values())
    if total == 0:
        return []
    generator = random.Random(seed)
    chosen: list[dict[str, object]] = []
    for key in sorted(strata):
        chats = sorted(
            strata[key], key=lambda row: (str(row["node"]), str(row["chat_id"]))
        )
        share = max(1, round(size * len(chats) / total))
        chosen.extend(generator.sample(chats, min(share, len(chats))))
    generator.shuffle(chosen)
    return sorted(
        chosen[:size], key=lambda row: (str(row["stratum"]), str(row["chat_id"]))
    )


def dashboard_request(
    chats: Sequence[dict[str, object]], token: str | None
) -> dict[str, object]:
    """The body of `/api/annotations/estimate`, or of `/start` with the
    estimate's token."""
    body: dict[str, object] = {
        "chats": [{"id": chat["chat_id"], "node": chat["node"]} for chat in chats],
    }
    if token:
        body["token"] = token
    return body


def collect(
    query: Query, chats: Sequence[dict[str, object]], version: int
) -> dict[str, object]:
    """Each sampled chat's latest annotation at annotator `version` and its
    dialogue, and the runs. A chat whose latest annotation is of an older
    version has none here, and names that version as `outdated`."""
    wanted = {(str(chat["node"]), str(chat["chat_id"])) for chat in chats}
    ids = ",".join(literal(chat_id) for _, chat_id in sorted(wanted))
    newest: dict[tuple[str, str], int] = {}
    for row in query(
        "SELECT node, chat_id, max(annotator_version) AS version FROM annotations"
        f" WHERE latest AND chat_id IN ({ids}) GROUP BY node, chat_id"
    ):
        newest[(str(row["node"]), str(row["chat_id"]))] = int(str(row["version"]))
    facts = query(
        "SELECT a.node, a.chat_id, a.state, a.model, a.annotator_version, a.reason, a.run_id,"
        " a.input_tokens, a.output_tokens, f.ordinal, f.facet, f.value, f.subject, f.statement,"
        " f.message_id, f.quote, f.sources"
        " FROM annotations a LEFT JOIN annotation_facts f"
        "   ON (f.source_id, f.chat_id, f.annotator, f.annotator_version, f.model)"
        "    = (a.source_id, a.chat_id, a.annotator, a.annotator_version, a.model) AND f.latest"
        f" WHERE a.latest AND a.annotator_version = {int(version)}"
        f" AND a.chat_id IN ({ids}) ORDER BY a.chat_id, f.ordinal"
    )
    annotations: dict[tuple[str, str], dict[str, object]] = {}
    for row in facts:
        key = (str(row["node"]), str(row["chat_id"]))
        if key not in wanted or int(str(row["annotator_version"])) != version:
            continue
        annotation = annotations.setdefault(
            key,
            {
                name: row[name]
                for name in (
                    "state",
                    "model",
                    "annotator_version",
                    "reason",
                    "run_id",
                    "input_tokens",
                    "output_tokens",
                )
            }
            | {"facts": []},
        )
        if row["facet"] is not None:
            facts_list = annotation["facts"]
            assert isinstance(facts_list, list)
            facts_list.append(
                {
                    name: row[name]
                    for name in (
                        "ordinal",
                        "facet",
                        "value",
                        "subject",
                        "statement",
                        "message_id",
                        "quote",
                    )
                }
                | {"sources": str(row.get("sources") or "").split()}
            )
    runs = query(
        "SELECT id, state, chats_planned, chats_done, chats_failed, chats_excluded,"
        " estimated_input_tokens, estimated_output_tokens, estimated_cost_usd,"
        " input_tokens, output_tokens, cost_usd FROM annotation_runs ORDER BY started_at"
    )
    collected = []
    for chat in chats:
        key = (str(chat["node"]), str(chat["chat_id"]))
        annotation = annotations.get(key)
        notes = []
        if annotation and int(str(annotation.get("annotator_version") or 1)) >= 2:
            notes = query(
                "SELECT item, chapter, kind, value, subject, statement, message_id, cited_by, quote"
                " FROM chapter_notes"
                f" WHERE node = {literal(key[0])} AND chat_id = {literal(key[1])}"
                f" AND annotator_version = {int(str(annotation['annotator_version']))}"
                f" AND model = {literal(str(annotation['model']))} AND status = 'ok'"
                " ORDER BY chapter, ordinal"
            )
        dialogue = query(
            "SELECT id, ordinal, role, origin, dialogue_text FROM messages"
            f" WHERE node = {literal(key[0])} AND chat_id = {literal(key[1])} AND has_dialogue"
            " ORDER BY ordinal"
        )
        summary = []
        if notes:
            summary = [
                {**row, "sources": str(row.get("sources") or "").split()}
                for row in query(
                    "SELECT ordinal, statement, sources FROM chat_summaries"
                    f" WHERE node = {literal(key[0])} AND chat_id = {literal(key[1])}"
                    " ORDER BY ordinal"
                )
            ]
        if annotation:
            annotation["facts"] = annotation_judging.with_lines(
                annotation["facts"],  # type: ignore[arg-type]
                notes,
            )
        outdated = newest.get(key)
        collected.append(
            {
                **chat,
                "annotation": annotation,
                "outdated": outdated if annotation is None and outdated else None,
                "notes": notes,
                "summary": summary,
                "dialogue": dialogue,
            }
        )
    return {"chats": collected, "runs": runs, "annotator_version": version}


def read_json(path: Path) -> object:
    return json.loads(path.read_text(encoding="utf-8"))


def write_json(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )


def main(argv: Sequence[str] | None = None, query: Query | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "command", choices=["sample", "request", "collect", "packets", "score"]
    )
    parser.add_argument(
        "--out", type=Path, required=True, help="the evaluation's directory"
    )
    parser.add_argument("--size", type=int, default=200)
    parser.add_argument("--seed", type=int, default=374)
    parser.add_argument(
        "--token", help="the estimate's token, to write a start request"
    )
    parser.add_argument("--mash", default="mash", help="the mash executable")
    parser.add_argument(
        "--annotator-version",
        type=int,
        help="the annotator version that counts (default: the service's current one)",
    )
    arguments = parser.parse_args(argv)
    run = query or mash_query(arguments.mash)
    out: Path = arguments.out
    version: int = arguments.annotator_version or annotator_version()
    if arguments.command == "sample":
        chosen = sample(run(CHATS_SQL), arguments.size, arguments.seed)
        write_json(out / "sample.json", chosen)
        print(f"{len(chosen)} chats sampled into {out / 'sample.json'}")
    elif arguments.command == "request":
        chats = read_json(out / "sample.json")
        assert isinstance(chats, list)
        write_json(out / "request.json", dashboard_request(chats, arguments.token))
        print(f"request for {len(chats)} chats in {out / 'request.json'}")
    elif arguments.command == "collect":
        chats = read_json(out / "sample.json")
        assert isinstance(chats, list)
        collected = collect(run, chats, version)
        write_json(out / "collected.json", collected)
        listed = collected["chats"]
        assert isinstance(listed, list)
        outdated = sum(1 for chat in listed if chat.get("outdated"))
        print(
            f"collected {len(chats)} chats into {out / 'collected.json'};"
            f" {outdated} have only an annotation older than version {version}"
        )
    elif arguments.command == "packets":
        collected = read_json(out / "collected.json")
        assert isinstance(collected, dict)
        count = annotation_judging.write_packets(
            collected, out, PACKET_CHARACTERS, LINE_CHARACTERS, version
        )
        print(
            f"{count} judge packets in {out / 'packets'}; verdicts go in {out / 'verdicts'}"
        )
    else:
        collected = read_json(out / "collected.json")
        assert isinstance(collected, dict)
        report = annotation_judging.score(collected, out / "verdicts")
        write_json(out / "report.json", report)
        print(annotation_judging.summary(report))
    return 0


if __name__ == "__main__":
    sys.exit(main())
