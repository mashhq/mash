"""Scoring for the question ladder's evaluation (stage 5), kept apart from the
runner so it can be tested without a dashboard. Every function reads the
answers the runner stored (`DIR/runs/<question>/run-<n>.json`) and the bank.

Routing: outcome-class accuracy; rung regret (the rung a plan reached
against the cheapest sufficient one, and the cost ratio against the
cheapest run of the same question); plan validity without a correction;
saved-question match precision over the bank's pairs, with negatives that
change a measure or grouping. Correctness: the figures an answer gives
against its reference builder result, tolerant of order, aliases and
rounding; penalised scores (+1 right, 0 a right abstention or
clarification, -c wrong) at c = 1 and 10. Faithfulness: every number in
prose equals a figure, and every citation's message exists, is in scope and
holds its quote (checked by the runner through `mash query`). Stability:
the same outcome and shape across runs, and anything right before and
wrong now.
"""

from __future__ import annotations

import re
from collections import Counter
from collections.abc import Iterable, Sequence

NUMBER = re.compile(r"(?<![A-Za-z_])\d[\d,]*(?:\.\d+)?")


def outcome_of(answer: dict) -> str:
    state = answer.get("header", {}).get("state", "answered")
    return {"answered": "answer", "waiting": "answer", "clarify": "clarify", "unanswerable": "unanswerable"}.get(state, state)


def top_rung(answer: dict) -> int:
    rungs = [int(step["rung"]) for step in answer.get("steps", []) if step.get("state") != "failed" and int(step["rung"]) < 5]
    return max(rungs, default=0)


def cost(answer: dict) -> float:
    spend = answer.get("spend", {})
    if spend.get("cost_usd") is not None:
        return float(spend["cost_usd"])
    return (spend.get("input_tokens", 0) + spend.get("output_tokens", 0)) / 1_000_000


def numbers_in(text: str) -> list[float]:
    return [float(found.replace(",", "")) for found in NUMBER.findall(text)]


def figures(answer: dict) -> list[float]:
    return [float(figure["value"]) for step in answer.get("steps", []) for figure in step.get("figures", [])]


def close(value: float, target: float) -> bool:
    return abs(value - target) <= max(0.5, abs(target) * 0.005)


def reference_values(result: dict) -> list[float]:
    """The numbers of a builder result's rows."""
    rows = result.get("result", result).get("rows", [])
    return [float(cell) for row in rows for cell in row if isinstance(cell, int | float) and not isinstance(cell, bool)]


def correct_numbers(answer: dict, reference: Sequence[float]) -> bool | None:
    """Whether the answer's figures hold every reference number; None when
    there is no reference."""
    if not reference:
        return None
    held = figures(answer)
    return all(any(close(value, target) for value in held) for target in reference)


def penalised(verdicts: Iterable[str], cost_of_wrong: float) -> float:
    """+1 right, 0 a right abstention or clarification, -c wrong; mean."""
    points = {"right": 1.0, "abstained": 0.0, "wrong": -cost_of_wrong}
    values = [points[verdict] for verdict in verdicts if verdict in points]
    return sum(values) / len(values) if values else 0.0


def verdict(item: dict, answer: dict, numbers_right: bool | None, planted: dict | None = None) -> str:
    expected = item["outcome"]
    got = outcome_of(answer)
    if expected != "answer":
        return "abstained" if got == expected else "wrong"
    if got != "answer":
        return "abstained"
    if numbers_right is False:
        return "wrong"
    if planted and planted.get("recall") is not None and planted["recall"] < 0.5:
        return "wrong"
    return "right"


def unsupported_numbers(answer: dict) -> list[str]:
    """Numbers in prose that equal no figure and appear in no cited quote."""
    held = figures(answer)
    loose = []
    for part in answer.get("parts", []):
        quotes = " ".join(str(c.get("quote") or "") for c in part.get("citations", []))
        for value in numbers_in(part.get("text", "")):
            if not any(close(value, figure) for figure in held) and str(int(value)) not in quotes and str(value) not in quotes:
                loose.append(str(value))
    return loose


def routing(bank: dict, runs: dict[str, list[dict]]) -> dict[str, object]:
    by_id = {item["id"]: item for item in bank["questions"]}
    outcome_hits, regret, ratios, uncorrected, total = Counter(), [], [], 0, 0
    for question, answers in runs.items():
        item = by_id.get(question)
        if not item:
            continue
        cheapest = min((cost(answer) for answer in answers), default=0.0)
        for answer in answers:
            total += 1
            outcome_hits["right" if outcome_of(answer) == item["outcome"] else "wrong"] += 1
            if item["outcome"] == "answer":
                regret.append(top_rung(answer) - int(item["cheapest_rung"]))
            if cheapest > 0:
                ratios.append(cost(answer) / cheapest)
            uncorrected += not answer.get("spend", {}).get("plan_corrected", False)
    return {
        "runs": total,
        "outcome_accuracy": outcome_hits["right"] / total if total else None,
        "rung_regret_mean": sum(regret) / len(regret) if regret else None,
        "rung_regret_above_zero": sum(r > 0 for r in regret),
        "cost_ratio_mean": sum(ratios) / len(ratios) if ratios else None,
        "plan_valid_without_correction": uncorrected / total if total else None,
    }


def saved_precision(results: Sequence[dict]) -> dict[str, object]:
    """Saved-question matching: positives must match, negatives must not."""
    true_positive = sum(r["matched"] for r in results if r["expected"])
    false_positive = sum(r["matched"] for r in results if not r["expected"])
    positives = sum(r["expected"] for r in results)
    return {
        "precision": true_positive / (true_positive + false_positive) if true_positive + false_positive else None,
        "recall": true_positive / positives if positives else None,
        "false_matches": false_positive,
    }


def stability(runs: dict[str, list[dict]], previous: dict[str, list[str]] | None = None, verdicts: dict[str, list[str]] | None = None) -> dict[str, object]:
    """Questions whose outcome or plan shape changed between runs, and those
    right in a previous evaluation and wrong now."""
    unstable = []
    for question, answers in runs.items():
        shapes = {repr(answer.get("plan", {}).get("steps")) for answer in answers}
        outcomes = {outcome_of(answer) for answer in answers}
        if len(shapes) > 1 or len(outcomes) > 1:
            unstable.append(question)
    regressed = []
    if previous and verdicts:
        for question, before in previous.items():
            if "right" in before and verdicts.get(question) and "right" not in verdicts[question]:
                regressed.append(question)
    return {"unstable": unstable, "previously_right_now_wrong": regressed}


def rung4(needles: Sequence[dict], tested: Sequence[dict], cited: Iterable[str], spent: float) -> dict[str, object]:
    """One chat search against the planted needles: needle recall,
    citation precision, cost, and the relevance test's precision and
    recall over the needles' chats."""
    cited = set(cited)
    planted = {needle["message"] for needle in needles}
    needle_chats = {needle["chat"] for needle in needles}
    passed = {test["chat_id"] for test in tested if test.get("relevant")}
    judged = {test["chat_id"] for test in tested}
    hits = len(planted & cited)
    return {
        "needle_recall": hits / len(planted) if planted else None,
        "citation_precision": len(cited & planted) / len(cited) if cited else None,
        "cost": spent,
        "test_precision": len(passed & needle_chats) / len(passed) if passed else None,
        "test_recall": len(passed & needle_chats) / len(needle_chats & judged) if needle_chats & judged else None,
    }
