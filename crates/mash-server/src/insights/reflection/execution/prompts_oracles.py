"""Capture real prompt reuse and size limits without model calls."""

from __future__ import annotations

import hashlib
import tempfile
from pathlib import Path
from unittest.mock import patch

import orjson
from mash.insights.reflection import service
from mash.insights.reflection.writeup_models import (
    ReflectionPromptsRequest,
    ReflectionRequest,
)
from test_reflection import PERIOD, at, november
from test_reflection_cache import judged


def capture(name: str) -> dict:
    built = november()
    _, scores = judged(built)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        with patch.object(service, "now", return_value="2026-12-01T12:00:00+00:00"):
            service.execute(
                ReflectionRequest(
                    operation="reflection",
                    dataset=built.dataset(),
                    period=PERIOD,
                    pushback=scores,
                ),
                root,
            )
        initial = {
            path.name: path.read_text()
            for path in sorted((root / "reflections").glob("*.json"))
        }
        if name == "changed-input":
            built.messages[1] = built.messages[1].model_copy(
                update={"content": "A different agent answer."}
            )
        elif name == "added":
            built.say(built.chats[1], "assistant", "A new answer.", at(20, 12))
            built.say(built.chats[1], "user", "Please fix that new answer.", at(20, 13))
        scorer = (
            None
            if name == "no-scorer"
            else "other"
            if name == "other-scorer"
            else "scorer-1"
        )
        limit = 1 if name == "over-limit" else 100
        request = ReflectionPromptsRequest(
            operation="reflection_prompts",
            dataset=built.dataset(),
            period=PERIOD,
            scorer=scorer,
            limit=limit,
        )
        result = service.prompts(request, root if name != "no-store" else None)
        after = {
            path.name: path.read_text()
            for path in sorted((root / "reflections").glob("*.json"))
        }
        assert initial == after, "a prompt read cannot prune paid work"
        return {
            "name": name,
            "dataset": request.dataset.model_dump(mode="json"),
            "period": PERIOD.model_dump(mode="json"),
            "files": initial,
            "store": name != "no-store",
            "scorer": scorer,
            "limit": limit,
            "expected": result.model_dump(mode="json"),
        }


def main() -> None:
    cases = [
        capture(name)
        for name in (
            "same-scorer",
            "no-scorer",
            "other-scorer",
            "changed-input",
            "added",
            "over-limit",
            "no-store",
        )
    ]
    raw = orjson.dumps({"cases": cases}, option=orjson.OPT_INDENT_2) + b"\n"
    Path(__file__).with_name("prompts_goldens.json").write_bytes(raw)
    print(
        f"captured {len(cases)} actual prompt reads; sha256={hashlib.sha256(raw).hexdigest()}"
    )


if __name__ == "__main__":
    main()
