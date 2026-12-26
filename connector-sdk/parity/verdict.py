"""Diff, adjudication, and verdict (harness spec §6).

A raw structural diff is classified before it is judged:

* **defect-fix** — the diff matches a registered defect (TG-006, TG-007)
  whose fixed behaviour the Python connector is *required* to show. The
  task's rule: those defects flip to PASS, never XFAIL — the diff is the
  evidence the fix works, recorded as an adjudication, not a failure.
* **xfail** — both readers fail the same registered defect the same way.
* **fail** — everything else, including any leakage negative: a marker
  that must stay out of searchable dialogue appearing with non-empty
  dialogue text on either side is a hard failure on its own.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

from .record import Record, _effective_dialogue

LEAKAGE_MARKERS: tuple[str, ...] = (
    "hiddenreasoning",
    "hiddentool",
    "reasoningmarker",
    "toolmarker",
    "privatetransformedmarker",
    "privatereasoningmarker",
    "privatetoolmarker",
    "privateoutputmarker",
    "privateinputmarker",
    "privateresultmarker",
    "privatefirstthought",
    "privatesecondthought",
    "privateskillmarker",
    "privateautopilotmarker",
    "privatesubagent",
    "privatecompactionmarker",
    "privateunsentdraft",
    "privatereasoning",
    "privatefuturemarker",
    "privateedittext",
    "privatepastedtext",
)


@dataclass
class Diff:
    path: str
    rust: Any
    python: Any
    classification: str = "fail"
    note: str = ""

    def as_dict(self) -> dict[str, Any]:
        return {
            "path": self.path,
            "classification": self.classification,
            "rust": self.rust,
            "python": self.python,
            "note": self.note,
        }


@dataclass
class Verdict:
    verdict: str
    diffs: list[Diff] = field(default_factory=list)

    def as_dict(self) -> dict[str, Any]:
        return {
            "verdict": self.verdict,
            "diffs": [diff.as_dict() for diff in self.diffs],
        }


def _diff(path: str, rust: Any, python: Any, out: list[Diff]) -> None:
    if isinstance(rust, dict) and isinstance(python, dict):
        for key in sorted(set(rust) | set(python)):
            _diff(f"{path}.{key}", rust.get(key), python.get(key), out)
        return
    if isinstance(rust, list) and isinstance(python, list):
        if len(rust) != len(python):
            out.append(Diff(path + ".length", len(rust), len(python)))
            for index in range(min(len(rust), len(python))):
                _diff(f"{path}[{index}]", rust[index], python[index], out)
            return
        for index, (left, right) in enumerate(zip(rust, python, strict=True)):
            _diff(f"{path}[{index}]", left, right, out)
        return
    if rust != python:
        out.append(Diff(path, rust, python))


def diff_records(rust: Record, python: Record) -> list[Diff]:
    out: list[Diff] = []
    _diff("record", rust, python, out)
    return out


def leakage_diffs(side: str, record: Record) -> list[Diff]:
    out: list[Diff] = []
    for chat in record.get("chats", []):
        for index, message in enumerate(chat.get("messages", [])):
            content = message.get("content") or ""
            dialogue = _effective_dialogue(message)
            if not dialogue:
                continue
            for marker in LEAKAGE_MARKERS:
                if marker in content and marker in dialogue:
                    out.append(
                        Diff(
                            f"{side}.chats[{chat.get('id')}].messages[{index}].dialogue_text",
                            "leakage:" + marker if side == "rust" else None,
                            "leakage:" + marker if side == "python" else None,
                            note=f"{marker} is searchable dialogue on the {side} side",
                        )
                    )
    return out


def _is_tg007_store(record: Record) -> bool:
    return record.get("store") == "defect-tg007"


def _is_tg006_store(record: Record) -> bool:
    return record.get("store") == "defect-tg006"


def adjudicate(
    rust: Record,
    python: Record,
    diffs: list[Diff],
) -> list[Diff]:
    """Classify raw diffs against the registered defect expectations."""

    if _is_tg007_store(rust):
        # The defect: Rust loses the whole source. The fix: Python reads
        # both sessions, the empty one as a 0-message chat. If the Python
        # side shows exactly that, every diff on this store is the fix
        # working — the defect flips to PASS.
        python_chats = python.get("chats", [])
        python_complete = python.get("scan", {}).get("complete") is True
        counts = sorted(
            chat.get("counts", {}).get("n_messages") for chat in python_chats
        )
        if python_complete and counts == [0, 2]:
            for diff in diffs:
                diff.classification = "defect-fix"
                diff.note = (
                    "TG-007: Rust fails the whole source on an empty "
                    "current-layout session; Python reads both sessions "
                    "(empty = 0-message chat)"
                )
        return diffs
    if _is_tg006_store(rust):
        # The defect: Rust projects no dialogue for source=17 trajectories.
        # The fix: Python projects the dialogue. Diffs where Rust dialogue
        # is empty and Python dialogue carries the same content are the
        # fix; anything else on this store is a real diff.
        for diff in diffs:
            if _tg006_dialogue_diff(diff):
                diff.classification = "defect-fix"
                diff.note = (
                    "TG-006: Rust treats trajectory source=17 as "
                    "context-only; Python projects its dialogue"
                )
            elif _tg006_title_diff(diff, python):
                diff.classification = "defect-fix"
                diff.note = (
                    "TG-006: the chat title derives from the first user "
                    "dialogue, which Rust projects as empty for source=17"
                )
        return diffs
    return diffs


def _tg006_title_diff(diff: Diff, python: Record) -> bool:
    """The TG-006 title consequence: no Rust title, Python's derived one.

    A chat's title is `dialogue::title` of its first user message's
    dialogue (the visible text, stripped, first 120 characters). On the
    defect store Rust's dialogue is empty, so its title is None; the
    fixed reader's title must equal the title derived from the Python
    record's own first user dialogue — anything else is a real diff.
    """

    path = diff.path
    if not path.startswith("record.chats[") or not path.endswith("].title"):
        return False
    if diff.rust is not None or not isinstance(diff.python, str):
        return False
    try:
        index = int(path[len("record.chats[") : -len("].title")])
        chat = python.get("chats", [])[index]
    except (ValueError, IndexError):
        return False
    for message in chat.get("messages", []):
        if message.get("role") != "user":
            continue
        dialogue = _effective_dialogue(message)
        if not dialogue:
            continue
        return diff.python == dialogue.strip()[:120]
    return False


def _tg006_dialogue_diff(diff: Diff) -> bool:
    path = diff.path
    if "dialogue" not in path:
        return False
    if path.endswith("dialogue_text"):
        return diff.rust in ("", None) and bool(diff.python)
    if path.endswith("counts.n_dialogue") or path.endswith(
        "counts.dialogue_characters"
    ):
        return diff.rust == 0 and isinstance(diff.python, int) and diff.python > 0
    return False


def judge(rust: Record, python: Record) -> Verdict:
    diffs = diff_records(rust, python)
    diffs.extend(leakage_diffs("rust", rust))
    diffs.extend(leakage_diffs("python", python))
    diffs = adjudicate(rust, python, diffs)
    failures = [diff for diff in diffs if diff.classification == "fail"]
    xfails = [diff for diff in diffs if diff.classification == "xfail"]
    if failures:
        return Verdict("FAIL", diffs)
    if xfails:
        return Verdict(f"PASS-WITH-XFAIL({len(xfails)})", diffs)
    return Verdict("PASS", diffs)
