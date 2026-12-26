"""Parity harness CLI (harness spec §6):

    python -m parity.run --connector copilot-cli [--tier A]
        [--stage-dir DIR] [--out report.json] [--skip-stage]

For every staged store of the connector it runs both readers through the
tolerant driver (L1: the store's own root; L2: all of the connector's
roots in one scan, plus a second full run whose record must equal the
first — the spec's idempotence requirement), builds the canonical parity
records, diffs them under the registered adjudications, and emits a
verdict per store with segmented timings.
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

from .driver import run_reader
from .record import build_record
from .stage import stage_all
from .verdict import judge

CONNECTORS: dict[str, dict[str, str]] = {
    "copilot-cli": {"python_module": "copilot_cli", "rust_provider": "copilot"},
    "copilot-chat": {"python_module": "copilot_chat", "rust_provider": "copilot"},
    "opencode": {"python_module": "opencode", "rust_provider": "opencode"},
    "antigravity": {"python_module": "antigravity", "rust_provider": "antigravity"},
    "grok": {"python_module": "grok", "rust_provider": "cursor"},
    "codex-rollouts": {"python_module": "codex", "rust_provider": "codex"},
    "codex-store": {"python_module": "codex_store", "rust_provider": "codex"},
    "claude": {"python_module": "claude", "rust_provider": "claude-code"},
}


def _worktree() -> Path:
    # connector-sdk/parity/run.py -> the product checkout is two levels up.
    return Path(__file__).resolve().parents[2]


def _argv(worktree: Path, connector: str, side: str, rust_provider: str) -> list[str]:
    if side == "rust":
        return [str(worktree / "target/debug/mash-agent-connector"), rust_provider]
    module = CONNECTORS[connector]["python_module"]
    python = worktree / "connector-sdk/.venv/bin/python"
    return [str(python), "-m", f"mash.connectors.{module}"]


def _run_store(
    worktree: Path,
    stage_dir: Path,
    connector: str,
    entry: dict,
) -> dict:
    root = stage_dir / entry["root"]
    stage_prefix = str(stage_dir)
    results: dict[str, object] = {"store": entry["name"], "root": entry["root"]}
    records: dict[str, dict] = {}
    for side in ("rust", "python"):
        argv = _argv(worktree, connector, side, entry["rust_provider"])
        first = run_reader(argv, [root])
        second = run_reader(argv, [root])
        record = build_record(connector, entry["name"], first, stage_prefix)
        repeat = build_record(connector, entry["name"], second, stage_prefix)
        records[side] = record
        results[f"{side}_seconds"] = round(first.wall_seconds, 3)
        results[f"{side}_idempotent"] = record == repeat
    verdict = judge(records["rust"], records["python"])
    results["verdict"] = verdict.as_dict()
    results["rust_record"] = records["rust"]
    results["python_record"] = records["python"]
    if not results["rust_idempotent"] or not results["python_idempotent"]:
        results["verdict"] = {
            "verdict": "FAIL",
            "diffs": verdict.as_dict()["diffs"]
            + [
                {
                    "path": "idempotence",
                    "classification": "fail",
                    "rust": results["rust_idempotent"],
                    "python": results["python_idempotent"],
                    "note": "a second scan/read of the unchanged store "
                    "changed the record",
                }
            ],
        }
    return results


def main() -> int:
    parser = argparse.ArgumentParser(prog="parity")
    parser.add_argument("--connector", required=True, choices=sorted(CONNECTORS))
    parser.add_argument("--tier", default="A", choices=["A"])
    parser.add_argument("--stage-dir", type=Path, default=Path("/tmp/parity-stage"))
    parser.add_argument("--out", type=Path, default=None)
    parser.add_argument("--skip-stage", action="store_true")
    args = parser.parse_args()

    worktree = _worktree()
    started = time.monotonic()
    entries = (
        json.loads((args.stage_dir / "manifest.json").read_text())
        if args.skip_stage
        else stage_all(worktree, args.stage_dir)
    )
    stage_seconds = time.monotonic() - started
    selected = [entry for entry in entries if entry["connector"] == args.connector]
    stores = [
        _run_store(worktree, args.stage_dir, args.connector, entry)
        for entry in selected
    ]
    verdicts = [store["verdict"]["verdict"] for store in stores]
    overall = (
        "FAIL"
        if any(verdict.startswith("FAIL") for verdict in verdicts)
        else "PASS-WITH-XFAIL"
        if any(verdict.startswith("PASS-WITH-XFAIL") for verdict in verdicts)
        else "PASS"
    )
    report = {
        "connector": args.connector,
        "tier": args.tier,
        "stage_seconds": round(stage_seconds, 3),
        "verdict": overall,
        "stores": stores,
    }
    text = json.dumps(report, indent=2)
    if args.out is not None:
        args.out.write_text(text)
    summary = {
        "connector": args.connector,
        "verdict": overall,
        "stage_seconds": report["stage_seconds"],
        "stores": {
            store["store"]: {
                "verdict": store["verdict"]["verdict"],
                "diffs": len(store["verdict"]["diffs"]),
                "rust_seconds": store["rust_seconds"],
                "python_seconds": store["python_seconds"],
            }
            for store in stores
        },
    }
    print(json.dumps(summary, indent=2))
    return 0 if overall != "FAIL" else 1


if __name__ == "__main__":
    raise SystemExit(main())
