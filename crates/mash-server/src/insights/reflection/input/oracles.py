"""Original current/previous runtime envelope validation on made-up records.

No saved store, model, network, fake history or replacement request validator.
Trust-boundary refusals are labelled separately from Python schema results.
"""

from __future__ import annotations

import copy
import hashlib
import json
import sys
from pathlib import Path

from mash.insights.errors import AnalyticsError
from mash.insights.models import Dataset
from mash.insights.reflection import context, history, sections, writeup
from mash.insights.reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionPromptsRequest,
    ReflectionRequest,
)
from pydantic import ValidationError
from test_reflection import PERIOD, november

ROOT = Path(__file__).resolve().parents[6]


def capture(name, body, *, trust_refusal=False, wire_boundary=False):
    models = {
        "reflection": ReflectionRequest,
        "reflection_prompts": ReflectionPromptsRequest,
        "reflection_facts": ReflectionFactsRequest,
    }
    checked = None
    error = None
    counted = None
    try:
        request = models[body["operation"]].model_validate(body)
        checked = request.model_dump(mode="json")
        if isinstance(request, ReflectionRequest) and request.writeup is not None:
            held = history.read(request.dataset, request.period)
            facts = context.build(
                held, request.interruptions, request.pushback, request.memory
            )
            try:
                writeup.validate(request.writeup, request.period, held, facts)
            except AnalyticsError as failure:
                error = str(failure)
            else:
                counted = writeup.with_shares(
                    sections.with_counts(request.writeup, facts), held
                ).model_dump(mode="json")
    except ValidationError:
        pass
    return {
        "name": name,
        "body": json.dumps(body, ensure_ascii=False, separators=(",", ":")),
        "accepted": checked is not None and not trust_refusal and not wire_boundary,
        "python_accepted": checked is not None,
        "trust_refusal": trust_refusal,
        "wire_boundary": wire_boundary,
        "checked": checked,
        "writeup_error": error,
        "counted": counted,
    }


def main():
    dataset = november().dataset().model_dump(mode="json")
    dataset["scope"] = {
        "start": PERIOD.bounds_ms()[0],
        "end": PERIOD.bounds_ms()[1],
        "exclude_subagents": False,
    }
    current = {
        "operation": "reflection",
        "dataset": dataset,
        "period": PERIOD.model_dump(mode="json"),
        "nodes": None,
        "interruptions": None,
        "writeup": None,
    }
    cases = [capture("current7-projected", current)]
    previous = copy.deepcopy(current)
    previous["dataset"].pop("scope")
    for source in previous["dataset"]["sources"]:
        source.pop("coverage")
    previous["dataset"].pop("format_version")
    cases.append(capture("previous6-real-dataset-defaults", previous))
    # Public Rust clients always send an integer version. Retain the existing
    # Dataset decoder boundary rather than emulate incidental Literal coercion.
    for version in [1.0, True]:
        body = copy.deepcopy(current)
        body["dataset"]["format_version"] = version
        cases.append(
            capture(
                f"public-integer-dataset-version-{version}", body, wire_boundary=True
            )
        )
    machine_only = copy.deepcopy(previous)
    machine_only["scope"] = {"nodes": ["laptop", "workstation"]}
    machine_only["nodes"] = ["workstation", "laptop"]
    cases.append(capture("previous6-machine-only-scope", machine_only))
    rich_legacy = copy.deepcopy(machine_only)
    rich_legacy["scope"]["projects"] = ["p"]
    cases.append(
        capture("legacy-cannot-assert-rich-scope", rich_legacy, trust_refusal=True)
    )
    prompts = {
        k: v for k, v in current.items() if k not in {"interruptions", "writeup"}
    }
    prompts.update(operation="reflection_prompts", limit=12000, scorer="paid-scorer")
    cases.append(capture("current7-prompts", prompts))
    facts = {
        "operation": "reflection_facts",
        "period": current["period"],
        "nodes": [],
        "fingerprint": "body-fingerprint-is-only-an-expectation",
    }
    cases.append(capture("current7-facts-empty-nodes", facts))
    empty = copy.deepcopy(current)
    empty["dataset"] = Dataset(sources=[], source_revision="empty").model_dump(
        mode="json"
    )
    empty["nodes"] = []
    cases.append(capture("explicit-empty-nodes", empty))
    empty["nodes"] = ["authorized-empty-machine"]
    cases.append(capture("selected-machine-with-no-source-rows", empty))
    scoped = copy.deepcopy(current)
    scoped["scope"] = {
        "nodes": ["workstation", "laptop", "laptop"],
        "projects": ["p", "p"],
    }
    scoped["nodes"] = ["laptop", "workstation", "laptop"]
    scoped["dataset"]["scope"].update(projects=["p"], exclude_subagents=True)
    cases.append(capture("canonical-scope-and-node-order", scoped))
    for name, body, path, value in [
        ("unknown-top-field", current, ["extra"], 1),
        ("dataset-version2", current, ["dataset", "format_version"], 2),
        ("dataset-record-array", current, ["dataset", "chats"], [[]]),
        ("period-record-array", current, ["period"], []),
        ("naive-period", current, ["period", "start"], "2026-11-01T00:00:00"),
        ("zero-period", current, ["period", "end"], current["period"]["start"]),
        ("unknown-zone", current, ["period", "time_zone"], "Invalid/Zone"),
        ("limit-zero", prompts, ["limit"], 0),
        ("limit12001", prompts, ["limit"], 12001),
        ("limit-bool", prompts, ["limit"], True),
        ("scorer-empty", prompts, ["scorer"], ""),
        ("scorer129-unicode", prompts, ["scorer"], "😀" * 129),
        ("fingerprint-empty", facts, ["fingerprint"], ""),
        ("fingerprint513", facts, ["fingerprint"], "😀" * 513),
        ("scope-node-mismatch", scoped, ["nodes"], ["other"]),
        ("scope-blank-c0", scoped, ["scope", "projects"], ["\u001c"]),
        ("scope-empty-list", scoped, ["scope", "projects"], []),
        ("facts-cannot-upload-dataset", facts, ["dataset"], dataset),
        (
            "interruption-zero",
            current,
            ["interruptions"],
            [{"source_id": "s-laptop", "chat_id": "billing", "count": 0}],
        ),
        ("memory-record-array", current, ["memory"], {"records": [[]], "links": []}),
        (
            "memory-unknown-field",
            current,
            ["memory"],
            {"records": [], "links": [], "extra": 1},
        ),
    ]:
        changed = copy.deepcopy(body)
        destination = changed
        for key in path[:-1]:
            destination = destination[key]
        destination[path[-1]] = value
        cases.append(capture(name, changed))
    for name, changed in [
        ("claim-period-differs", {"start": 0}),
        ("claim-extra-project", {"projects": ["hidden"]}),
    ]:
        body = copy.deepcopy(current)
        body["dataset"]["scope"].update(changed)
        cases.append(capture(name, body, trust_refusal=True))
    body = copy.deepcopy(current)
    body["nodes"] = ["other"]
    cases.append(
        capture("claim-source-outside-selected-nodes", body, trust_refusal=True)
    )
    body = copy.deepcopy(current)
    body["memory"] = {"records": [], "links": [], "reads": []}
    cases.append(capture("memory-schema-valid-but-not-authority", body))
    body = copy.deepcopy(current)
    body["pushback"] = {
        "service": "typesafe",
        "model": "synthetic-model",
        "scorer": "paid-scorer",
        "threshold": 0.5,
        "input_tokens": 575,
        "scores": [
            {
                "ref": {
                    "source_id": "s-laptop",
                    "chat_id": "billing",
                    "message_id": "billing-m2",
                },
                "score": 0.9,
            }
        ],
    }
    cases.append(capture("paid-scores-with-legacy-null-input", body))
    for name, changes in [
        ("score-outside-probability", {"threshold": 1.1}),
        ("unknown-decision-service", {"service": "other"}),
        ("empty-paid-model", {"model": ""}),
    ]:
        changed = copy.deepcopy(body)
        changed["pushback"].update(changes)
        cases.append(capture(name, changed))
    body = copy.deepcopy(current)
    body["memory"] = {
        "records": [
            {
                "source_id": "s",
                "node": "n",
                "id": "record",
                "revision": 1,
                "kind": "note",
                "body": "service-owned memory",
                "first_saved_at": 0,
            }
        ],
        "links": [],
    }
    cases.append(capture("complete-memory-row-is-not-authority", body))
    changed = copy.deepcopy(body)
    changed["memory"]["records"][0]["revision"] = 0
    cases.append(capture("memory-revision-zero", changed))
    fixtures = json.loads(
        (
            ROOT / "crates/mash-server/src/insights/reflection/checks/goldens.json"
        ).read_text()
    )
    original = next(
        c for c in fixtures["cases"] if c["name"] == "automation-real-repeat-counts"
    )
    for name in [
        "omitted-writeup-and-counter-defaults",
        "negative-provisional-counts",
        "negative-provisional-counts-invalid-repeat",
    ]:
        body = copy.deepcopy(current)
        body["dataset"] = original["dataset"]
        body["writeup"] = copy.deepcopy(original["writeup"])
        if name.startswith("omitted"):
            body["writeup"].pop("kind")
            body["writeup"].pop("format_version")
            body["writeup"]["automations"][0].pop("times")
            body["writeup"]["automations"][0].pop("chats")
        else:
            body["writeup"]["automations"][0].update(times=-77, chats=-88)
            body["writeup"]["areas"][0]["projects"] = [
                {"name": "invented", "share": 0.3, "chats": -99}
            ]
            if name.endswith("invalid-repeat"):
                body["writeup"]["automations"][0]["based_on"]["n"] = 9999
        cases.append(capture(name, body))
    root = ROOT / "insights/src/mash/insights"
    paths = [
        root / "reflection/writeup_models.py",
        root / "reports/document_scope.py",
        root / "reflection/memory.py",
    ]
    output = {
        "provenance": {
            str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in paths
        },
        "cases": cases,
    }
    sys.stdout.write(json.dumps(output, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    main()
