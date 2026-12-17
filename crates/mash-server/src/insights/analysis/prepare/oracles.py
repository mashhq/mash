"""Regenerate synthetic stage goldens with the installed locked Python runtime.

No history, credentials, inference or service calls. Invoke with PYTHONPATH set
to this checkout's insights/src and the existing locked Insights interpreter.
"""

from __future__ import annotations

import copy
import platform
from pathlib import Path
from typing import Any

import orjson
import pydantic
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.selection import prepare
from mash.insights.errors import AnalyticsError
from mash.insights.models import Dataset


def dataset() -> dict[str, Any]:
    """Two sources deliberately reuse chat and turn IDs; order is not ordinal."""
    result: dict[str, Any] = {
        "source_revision": "synthetic-r1",
        "sources": [
            {
                "id": name,
                "node": name,
                "revision": 3,
                "record_revision": "r1",
                "schema_version": 68,
                "coverage": "complete",
            }
            for name in ("laptop", "server")
        ],
        "warnings": ["synthetic warning"],
        "chats": [],
        "turns": [],
        "messages": [],
        "excluded_undated_messages": 7,
        "excluded_automated_messages": 11,
    }
    for source, agent in (("laptop", "codex"), ("server", "claude-code")):
        result["chats"].append(
            {
                "source_id": source,
                "id": "chat",
                "agent": agent,
                "project": "mash",
                "title": "",
            }
        )
        for index, content in enumerate(
            ("Design the search index", "okok", "yes", "Use PostgreSQL")
        ):
            result["turns"].append(
                {
                    "source_id": source,
                    "chat_id": "chat",
                    "id": f"t{index}",
                    "boundary": "user_reply",
                    "closed": True,
                }
            )
            result["messages"].append(
                {
                    "source_id": source,
                    "chat_id": "chat",
                    "turn_id": f"t{index}",
                    "id": f"m{index}",
                    "ordinal": index,
                    "role": "user",
                    "content": content,
                    "created_at": 1735689600000 + index * 86400000,
                }
            )
    result["messages"].reverse()
    return result


def generate() -> dict[str, Any]:
    cases: list[dict[str, Any]] = []

    def add(name: str, data: dict[str, Any] | None = None, **options: Any) -> None:
        canonical = Dataset.model_validate(data if data is not None else dataset())
        request = AnalysisOptions.model_validate({"action": "prepare", **options})
        case = {
            "name": name,
            "dataset": canonical.model_dump(mode="json"),
            "options": request.model_dump(mode="json"),
        }
        try:
            case["result"] = prepare(canonical, request).model_dump(mode="json")
        except AnalyticsError as error:
            case["error"] = error.code
        cases.append(case)

    add("chat-default")
    add("turn-default", unit="turn")
    for mode in ("keep", "exclude", "context"):
        add(f"ack-{mode}", unit="turn", controls={"acknowledgement_mode": mode})
    for size, seed in ((1, 0), (3, 42), (7, 4294967295)):
        add(f"sample-{size}-{seed}", unit="turn", sample_size=size, seed=seed)
    add("unit-budget", unit="turn", limits={"max_units": 2})
    add("text-byte-budget", unit="turn", limits={"max_text_bytes": 3})
    add(
        "unknown-chat",
        selection={"chats": [{"source_id": "laptop", "chat_id": "absent"}]},
    )
    add("unknown-source", selection={"sources": ["absent"]})
    add(
        "unknown-turn",
        unit="turn",
        selection={
            "turns": [{"source_id": "laptop", "chat_id": "chat", "turn_id": "absent"}]
        },
    )
    add("empty-selection", selection={"chats": []})
    add(
        "intersect-source-agent-project",
        selection={"sources": ["laptop"], "agents": ["codex"], "projects": ["mash"]},
    )
    add("empty-project-intersection", selection={"projects": []})
    changed = dataset()
    changed["chats"][0]["is_subagent"] = True
    add("scope-subagents", changed, unit="turn", selection={"exclude_subagents": True})
    add(
        "controls-subagents", changed, unit="turn", controls={"exclude_subagents": True}
    )
    changed = dataset()
    changed["messages"][0]["created_at"] = None
    add(
        "half-open-date",
        changed,
        unit="turn",
        selection={"start": "2025-01-02T00:00:00Z", "end": "2025-01-04T00:00:00Z"},
    )
    for zone in ("UTC", "Europe/Berlin", "America/Havana", "Pacific/Apia"):
        changed = dataset()
        times = [-1, 1615705200000, 1636261200000, 1325239200000]
        for index, message in enumerate(changed["messages"]):
            message["created_at"] = times[index % 4]
        add(f"calendar-{zone}", changed, time_zone=zone)
    changed = dataset()
    changed["messages"][0].update(
        content="tool envelope", dialogue_text="projected dialogue"
    )
    changed["messages"][1]["dialogue_text"] = ""
    changed["messages"][2]["role"] = "assistant"
    changed["messages"][3]["role"] = "tool"
    add("dialogue-overrides-user", changed, unit="turn")
    add("dialogue-overrides-both", changed, unit="turn", text="dialogue")
    changed = dataset()
    changed["messages"][0]["origin"] = "agent"
    add("canonical-origin-already-projected", changed)
    changed = dataset()
    for row in changed["chats"]:
        if row["source_id"] == "laptop":
            row.update(id="custom:exporter:chat", agent="custom")
    for row in changed["messages"] + changed["turns"]:
        if row["source_id"] == "laptop":
            row["chat_id"] = "custom:exporter:chat"
    add("custom-exporter", changed, selection={"exporters": ["exporter"]})
    changed = dataset()
    for index, row in enumerate(changed["chats"]):
        old = row["id"]
        row["id"] = 'é\\"\n' if index == 0 else "\\a"
        for item in changed["messages"] + changed["turns"]:
            if item["source_id"] == row["source_id"] and item["chat_id"] == old:
                item["chat_id"] = row["id"]
    add("escaped-identity-sampling", changed, unit="turn", sample_size=3, seed=11)
    changed = dataset()
    for index, row in enumerate(changed["messages"]):
        row["content"] = (
            "./src/main.rs https://host/file.rs /tmp/key.txt C:\\models\\x.onnx "
            "naïve/été.rs Σ σ ς İ ı I i ſ s K k \u001c"
        ) + str(index)
    add(
        "paths-and-unicode-phrases",
        changed,
        controls={"exclude_paths": True, "exclude_terms": ["σ", "i", "s", "k"]},
    )
    changed = dataset()
    repeated = "A synthetic repeated paragraph with sufficient characters to meet the eighty character minimum."
    for row in changed["messages"]:
        row["content"] = repeated + "\n\nunique " + row["id"]
    add(
        "repeat-two-chats-not-three",
        changed,
        unit="turn",
        controls={"exclude_repeated_paragraphs": True},
    )
    third = copy.deepcopy(changed["chats"][0])
    third["id"] = "third"
    changed["chats"].append(third)
    changed["messages"].append(
        {
            "source_id": "laptop",
            "chat_id": "third",
            "id": "third-message",
            "ordinal": 0,
            "role": "user",
            "content": repeated + "\n\nnew",
        }
    )
    add(
        "repeat-three-distinct-chats",
        changed,
        controls={"exclude_repeated_paragraphs": True},
    )
    changed = dataset()
    changed["messages"][0]["content"] = (
        "<side-sessions-event>complete</side-sessions-event>\nkept"
    )
    changed["messages"][1]["content"] = (
        "```xml\n<side-sessions-event>example</side-sessions-event>\n```"
    )
    changed["messages"][2]["content"] = "<side-sessions-event>"
    changed["messages"][3]["content"] = "</side-sessions-event>"
    add(
        "runtime-notices-per-message",
        changed,
        controls={"exclude_runtime_notices": True},
    )
    add(
        "guidance-exact-fingerprints",
        controls={
            "focus": {"description": "Search focus", "min_similarity": 0.35},
            "categories": [
                {
                    "id": "search",
                    "name": "Search",
                    "description": "Index work",
                    "examples": ["Unicode é", 'line\nquote"'],
                }
            ],
        },
    )
    changed = dataset()
    changed["messages"][0]["content"] = "\u001c \u001f"
    add("python-whitespace-empty", changed, unit="turn")
    changed = dataset()
    changed["messages"].append(copy.deepcopy(changed["messages"][0]))
    add("duplicate-message", changed)
    changed = dataset()
    changed["messages"][0]["turn_id"] = "unknown"
    add("invalid-turn-reference", changed)
    return {
        "python": platform.python_version(),
        "pydantic": pydantic.__version__,
        "orjson": orjson.__version__,
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "cases": cases,
    }


if __name__ == "__main__":
    Path(__file__).with_name("stage_goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
