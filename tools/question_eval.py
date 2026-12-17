#!/usr/bin/env python3
"""Evaluate the question ladder (stage 5) against a running `mash dash`, with
the real configured model. The coordinating session runs it; nothing here
reads a credential: the dashboard holds the model key.

    prepare     make reports holding the bank's questions as sections (one
                report per period, at most 40 sections each):
                DIR/sections.json
    run         answer every section --runs times; a budget for reading
                chats is approved only up to --approve-up-to US dollars:
                DIR/runs/<question>/run-<n>.json
    saved       the saved-question pairs: save each method, then ask the
                phrasings that must and must not match it: DIR/saved.json
    rung4       the equal-cost comparison on planted needles: fixed-12
                `read_chats` against budgeted `read_search` at matched
                spend: DIR/rung4.json (planted corpus: question_planted.py)
    faithful    check every citation through `mash query`: the message
                exists, is in the answer's scope, and holds its quote:
                DIR/faithful.json
    packets     a sample of answer parts with their cited messages for
                independent judges (citation recall and precision), and
                for rung-4 pairs both orders: DIR/packets.json
    references  run each numeric question's reference builder request over
                the scope its answer resolved: DIR/references.json
    score       routing, correctness, penalised scores, faithfulness and
                stability (against --previous DIR): DIR/scores.json

Use a throwaway service holding the planted history for the planted and
needle questions (tools/question_planted.py), and a real one only for
counts; report counts and rates, never chat text.
"""

from __future__ import annotations

import argparse
import json
import random
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import question_score as score

BANK = Path(__file__).with_name("question_bank.json")
# Each report's period holds what its questions name: "this month" is the
# current calendar month (offset 0; -1 is the previous one), and "last week"
# and "yesterday" lie within the last fourteen and two days.
PERIODS = {
    "month": {"mode": "month", "month": None, "offset": 0},
    "week": {"mode": "rolling", "days": 14},
    "november": {"mode": "fixed", "start": "2026-11-01", "through": "2026-11-30"},
    "year": {"mode": "rolling", "days": 365},
    "day": {"mode": "rolling", "days": 2},
    # All history, as far back as the service answers: a rolling year.
    None: {"mode": "rolling", "days": 366},
}


class Dash:
    def __init__(self, url: str):
        self.url = url.rstrip("/")

    def post(self, path: str, body: object, timeout: float = 400) -> dict:
        request = urllib.request.Request(
            self.url + path,
            data=json.dumps(body).encode(),
            headers={"Content-Type": "application/json", "Origin": self.url},
            method="POST",
        )
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.loads(response.read())


def write(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")


def read(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def section(identifier: str, question: str, plan: dict | None = None) -> dict:
    held = {"type": "question", "id": identifier, "question": question, "enabled": True, "width": "wide"}
    if plan:
        held |= {"plan": plan, "planned_at": "2026-12-16T00:00:00Z"}
    return held


def report(dash: Dash, name: str, period: dict, sections: list[dict], zone: str) -> dict:
    definition = {"name": name, "scope": {"exclude_subagents": True}, "period": period, "time_zone": zone, "sections": sections}
    saved = dash.post("/api/insights/documents", {"action": "save", "definition": definition, "id": None, "expected_revision": None})
    return saved["reports"][0]


def prepare(dash: Dash, out: Path, zone: str) -> None:
    bank = read(BANK)
    groups: dict[str | None, list[dict]] = {}
    for item in bank["questions"]:
        groups.setdefault(item["period"], []).append(item)
    placed = []
    for period, items in groups.items():
        for start in range(0, len(items), 40):
            chunk = items[start : start + 40]
            sections = [section(item["id"].replace("-", "_"), item["question"]) for item in chunk]
            saved = report(dash, f"Question bank {period or 'all'} {start // 40}", PERIODS[period], sections, zone)
            placed += [{"question": item["id"], "report": saved["id"], "section": item["id"].replace("-", "_")} for item in chunk]
    write(out / "sections.json", placed)
    print(f"{len(placed)} questions in reports")


def ask(dash: Dash, report_id: str, section_id: str, **extra: object) -> dict:
    current = dash.post("/api/insights/documents", {"action": "get", "id": report_id})["reports"][0]
    page = dash.post("/api/insights/documents/read", {"id": report_id, "expected_revision": current["revision"]})
    body = {
        "id": report_id,
        "expected_revision": current["revision"],
        "expected_scope_key": page["prepared"]["scope_key"],
        "section_id": section_id,
        "consent": True,
        "approved": None,
        "alternative": None,
    } | extra
    began = time.monotonic()
    found = dash.post("/api/insights/documents/question", body)
    return {"answer": found["answer"], "seconds": round(time.monotonic() - began, 2), "scope_key": page["prepared"]["scope_key"]}


def run(dash: Dash, out: Path, runs: int, approve_up_to: float) -> None:
    for placed in read(out / "sections.json"):
        for number in range(runs):
            target = out / "runs" / placed["question"] / f"run-{number}.json"
            if target.exists():
                continue
            try:
                found = ask(dash, placed["report"], placed["section"])
                budget = found["answer"].get("pending")
                if budget and (budget.get("max_cost_usd") or 1e9) <= approve_up_to:
                    found = ask(dash, placed["report"], placed["section"], approved=budget["token"]) | {"approved": budget}
            except Exception as error:  # noqa: BLE001 - a failed question is a result
                found = {"error": str(error)}
            write(target, found)


def saved(dash: Dash, out: Path, zone: str) -> None:
    results = []
    for pair in read(BANK)["saved_pairs"]:
        held = report(dash, "Saved pair", PERIODS["month"], [section("asked", pair["saved"])], zone)
        first = ask(dash, held["id"], "asked")["answer"]
        dash.post("/api/insights/questions/save", {"question": pair["saved"], "plan": first["plan"]})
        for phrasing, expected in [(p, True) for p in pair["matches"]] + [(p, False) for p in pair["must_not_match"]]:
            probe = report(dash, "Saved probe", PERIODS["month"], [section("probe", phrasing)], zone)
            answer = ask(dash, probe["id"], "probe")["answer"]
            results.append({"saved": pair["saved"], "asked": phrasing, "expected": expected, "matched": bool(answer["header"].get("saved"))})
    write(out / "saved.json", {"results": results, "score": score.saved_precision(results)})


def rung4(dash: Dash, out: Path, truth_path: Path, zone: str, mash: str) -> None:
    import annotation_eval
    import question_planted

    truth = read(truth_path)
    planted = question_planted.planted_messages(question_planted.planted_chats(truth_path.parent), annotation_eval.mash_query(mash))
    rows = []
    for needle in truth["needles"]:
        question = f"What is the host for the {needle['topic']} called?"
        fixed = {"interpretation": question, "outcome": "answer", "steps": [
            {"id": "lines", "need": "the chats", "method": {"kind": "read_chats", "chats": 12}}]}
        search = {"interpretation": question, "outcome": "answer", "subqueries": [needle["topic"]], "steps": [
            {"id": "found", "need": "the chapter", "method": {"kind": "read_search", "words": needle["topic"].lower().split(), "facets": [], "focus": f"the host for the {needle['topic']}"}}]}
        held = report(dash, "Rung 4", PERIODS[None], [section("fixed", question, fixed), section("search", question, search)], zone)
        result = {"needle": needle["message"], "older": needle["older"], "long": needle["long"]}
        spent = None
        for name in ("fixed", "search"):
            first = ask(dash, held["id"], name)["answer"]
            budget = first.get("pending") or {}
            # Matched spend: the search may not be approved beyond what the
            # fixed read spent.
            if name == "search" and spent is not None and (budget.get("likely_cost_usd") or 0) > spent * 1.1:
                result[name] = {"skipped": "over the fixed read's spend", "budget": budget}
                continue
            answer = ask(dash, held["id"], name, approved=budget.get("token"))["answer"]
            step = answer["steps"][0]
            cited = question_planted.cited(answer, planted)
            result[name] = score.rung4([needle], (step.get("search") or {}).get("tests", []), cited, score.cost(answer)) | {
                "stopped": (step.get("search") or {}).get("stopped"),
                "requests": answer.get("spend", {}).get("requests"),
            }
            if name == "fixed":
                spent = score.cost(answer)
        rows.append(result)
    write(out / "rung4.json", rows)


def faithful(out: Path, mash: str) -> None:
    def query(sql: str) -> list[dict]:
        done = subprocess.run([mash, "query", "--json", "--sql", sql, "--limit", "10"], capture_output=True, text=True, check=False)
        return json.loads(done.stdout or "{}").get("rows", []) if done.returncode == 0 else []

    checks = []
    for path in sorted((out / "runs").glob("*/run-*.json")):
        answer = read(path).get("answer")
        if not answer:
            continue
        scope = answer.get("scope", {})
        for part in answer.get("parts", []):
            for citation in part.get("citations", []):
                message = citation.get("message_id")
                if not message:
                    continue
                safe = message.replace("'", "''")
                rows = query(f"SELECT dialogue_text, created_at FROM messages WHERE id = '{safe}'")
                text = str(rows[0].get("dialogue_text") or "") if rows else ""
                checks.append({
                    "answer": str(path.relative_to(out)),
                    "exists": bool(rows),
                    "quote_matches": not citation.get("quote") or str(citation["quote"]).lower()[:40] in text.lower(),
                    "in_scope": bool(rows) and (scope.get("start") is None or str(rows[0].get("created_at")) >= time.strftime("%Y-%m-%d", time.gmtime(scope["start"] / 1000))),
                })
        checks.append({"answer": str(path.relative_to(out)), "unsupported_numbers": score.unsupported_numbers(answer)})
    write(out / "faithful.json", checks)


def packets(out: Path, size: int, seed: int) -> None:
    parts = []
    for path in sorted((out / "runs").glob("*/run-*.json")):
        answer = read(path).get("answer") or {}
        parts += [{"answer": str(path.relative_to(out)), "question": answer.get("question"), "part": part} for part in answer.get("parts", [])]
    random.Random(seed).shuffle(parts)
    rung4_rows = read(out / "rung4.json") if (out / "rung4.json").exists() else []
    pairs = [{"needle": row["needle"], "orders": [["fixed", "search"], ["search", "fixed"]]} for row in rung4_rows]
    write(out / "packets.json", {"instructions": "For each part, judge whether its cited messages support every claim (recall) and whether each citation supports it (precision). For pairs, judge in both orders; keep only consistent verdicts.", "parts": parts[:size], "pairs": pairs})


def references(dash: Dash, out: Path) -> None:
    bank = {item["id"]: item for item in read(BANK)["questions"]}
    values: dict[str, list[float]] = {}
    for path in sorted((out / "runs").glob("*/run-0.json")):
        item = bank.get(path.parent.name)
        answer = read(path).get("answer")
        reference = (item or {}).get("reference") or {}
        if not answer or reference.get("kind") != "builder":
            continue
        request = dict(reference["value"]) | {"selection": answer["scope"]}
        try:
            found = dash.post("/api/insights/builder/query", {"request": request, "chart": None})
            values[path.parent.name] = score.reference_values(found)
        except Exception as error:  # noqa: BLE001 - a reference that fails scores nothing
            print(f"reference for {path.parent.name} failed: {error}", file=sys.stderr)
    write(out / "references.json", values)


def scores(out: Path, previous: Path | None, planted: Path | None = None) -> None:
    bank = read(BANK)
    # question_planted.py score's per-run recall, in the same run order.
    recalls = read(planted / "planted-scores.json") if planted else {}
    runs: dict[str, list[dict]] = {}
    for path in sorted((out / "runs").glob("*/run-*.json")):
        found = read(path)
        if "answer" in found:
            runs.setdefault(path.parent.name, []).append(found["answer"])
    verdicts: dict[str, list[str]] = {}
    references = read(out / "references.json") if (out / "references.json").exists() else {}
    for item in bank["questions"]:
        for number, answer in enumerate(runs.get(item["id"], [])):
            numbers = score.correct_numbers(answer, references.get(item["id"], []))
            held = recalls.get(item["id"], [])
            verdicts.setdefault(item["id"], []).append(score.verdict(item, answer, numbers, held[number] if number < len(held) else None))
    flat = [v for values in verdicts.values() for v in values]
    before = read(previous / "scores.json")["verdicts"] if previous else None
    write(out / "scores.json", {
        "routing": score.routing(bank, runs),
        "penalised": {"c1": score.penalised(flat, 1), "c10": score.penalised(flat, 10)},
        "verdicts": verdicts,
        "stability": score.stability(runs, before, verdicts),
        "cost_by_rung": {str(rung): sum(score.cost(a) for answers in runs.values() for a in answers if score.top_rung(a) == rung) for rung in range(6)},
    })


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["prepare", "run", "saved", "rung4", "faithful", "packets", "references", "score"])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--dash", default="http://127.0.0.1:8790")
    parser.add_argument("--zone", default="UTC")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--approve-up-to", type=float, default=0.0)
    parser.add_argument("--truth", type=Path, help="rung4: the planted question-truth.json")
    parser.add_argument("--mash", default="mash")
    parser.add_argument("--size", type=int, default=60)
    parser.add_argument("--seed", type=int, default=374)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--planted", type=Path, help="score: the planted directory holding planted-scores.json")
    arguments = parser.parse_args(argv)
    dash = Dash(arguments.dash)
    match arguments.command:
        case "prepare":
            prepare(dash, arguments.out, arguments.zone)
        case "run":
            run(dash, arguments.out, arguments.runs, arguments.approve_up_to)
        case "saved":
            saved(dash, arguments.out, arguments.zone)
        case "rung4":
            rung4(dash, arguments.out, arguments.truth, arguments.zone, arguments.mash)
        case "faithful":
            faithful(arguments.out, arguments.mash)
        case "packets":
            packets(arguments.out, arguments.size, arguments.seed)
        case "references":
            references(dash, arguments.out)
        case _:
            scores(arguments.out, arguments.previous, arguments.planted)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
