"""Capture the original saved-writeup and cache lifecycle on synthetic history."""

from __future__ import annotations

import hashlib
import tempfile
from pathlib import Path
from unittest.mock import patch

import orjson
from mash.insights.reflection import service
from mash.insights.reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionRequest,
)
from mash.insights.reports.reflections import ReflectionStore
from test_reflection import PERIOD, at, november, writeup
from test_reflection_memory import settled
from test_reflection_sections import automation, changed, repeated_month

SAVED_AT = "2026-12-01T12:00:00+00:00"
READ_AT = "2026-12-02T12:00:00+00:00"


def files(root: Path) -> dict[str, str]:
    return {
        path.name: path.read_text()
        for path in sorted((root / "reflections").glob("*.json"))
    }


def capture(name: str) -> dict:
    built = repeated_month() if name == "automation-stale" else november()
    initial = (
        changed(built, automations=[automation(1, "fmt1-m0")])
        if name == "automation-stale"
        else writeup()
    )
    memory = settled() if name.startswith("memory-") else None
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        store = ReflectionStore(root)
        if name not in {"new", "memory-new"}:
            with patch.object(service, "now", return_value=SAVED_AT):
                service.execute(
                    ReflectionRequest(
                        operation="reflection",
                        dataset=built.dataset(),
                        period=PERIOD,
                        writeup=initial,
                        fingerprint="f1",
                        memory=None if name == "memory-adopt" else memory,
                    ),
                    root,
                )
        fingerprint = "f1"
        if name == "automation-stale":
            built.say(built.chats[0], "user", built.messages[0].content, at(28, 12))
            fingerprint = "f2"
        if name == "memory-changed":
            assert memory is not None
            memory.records[0] = memory.records[0].model_copy(update={"revision": 2})
            fingerprint = "f2"
        elif name == "memory-forgotten":
            assert memory is not None
            memory = memory.model_copy(update={"records": memory.records[1:]})
            fingerprint = "f2"
        elif name == "memory-unknown":
            memory = None
        if name in {"changed", "removed-chat", "removed-citation", "renamed"}:
            fingerprint = "f2"
        if name == "changed":
            built.say(built.chats[1], "user", "One more November prompt", at(20, 12))
        elif name == "removed-chat":
            built.messages = [row for row in built.messages if row.chat_id != "web"]
        elif name == "removed-citation":
            built.messages = [row for row in built.messages if row.id != "billing-m0"]
        elif name == "renamed":
            built.chats[0] = built.chats[0].model_copy(update={"title": "Renamed"})
        elif name in {"adopt", "other-writer"}:
            saved = store.get(None, PERIOD)
            assert saved is not None
            if name == "adopt":
                saved = saved.model_copy(update={"month_fingerprint": None})
            else:
                saved = saved.model_copy(
                    update={
                        "writeup": saved.writeup.model_copy(
                            update={
                                "generated_by": saved.writeup.generated_by.model_copy(
                                    update={"via": "agent"}
                                )
                            }
                        )
                    }
                )
            store.save(saved)
        incoming = writeup() if name in {"new", "memory-new"} else None
        before = files(root)
        request = ReflectionRequest(
            operation="reflection",
            dataset=built.dataset(),
            period=PERIOD,
            writeup=incoming,
            fingerprint=fingerprint,
            memory=memory,
        )
        with patch.object(service, "now", return_value=READ_AT):
            result = service.execute(request, root)
        after = files(root)
        cached = service.cached(
            ReflectionFactsRequest(
                operation="reflection_facts",
                period=PERIOD,
                fingerprint=fingerprint,
            ),
            root,
        )
        return {
            "name": name,
            "dataset": request.dataset.model_dump(mode="json"),
            "period": PERIOD.model_dump(mode="json"),
            "fingerprint": fingerprint,
            "incoming": None if incoming is None else incoming.model_dump(mode="json"),
            "memory": None if memory is None else memory.model_dump(mode="json"),
            "before": before,
            "after": after,
            "result": result.model_dump(mode="json"),
            "cached": None if cached is None else cached.model_dump(mode="json"),
        }


def main() -> None:
    cases = [
        capture(name)
        for name in (
            "new",
            "unchanged",
            "changed",
            "removed-chat",
            "removed-citation",
            "renamed",
            "adopt",
            "other-writer",
            "memory-new",
            "memory-changed",
            "memory-forgotten",
            "memory-unknown",
            "memory-adopt",
            "automation-stale",
        )
    ]
    source = Path(service.__file__)
    output = {
        "source_sha256": hashlib.sha256(source.read_bytes()).hexdigest(),
        "code": service.facts_code(),
        "saved_at": READ_AT,
        "cases": cases,
    }
    raw = orjson.dumps(output, option=orjson.OPT_INDENT_2) + b"\n"
    Path(__file__).with_name("goldens.json").write_bytes(raw)
    print(
        f"captured {len(cases)} original lifecycles; sha256={hashlib.sha256(raw).hexdigest()}"
    )


if __name__ == "__main__":
    main()
