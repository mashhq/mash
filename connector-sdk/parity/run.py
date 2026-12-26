"""Parity harness CLI (harness spec §6):

    python -m parity.run --connector copilot-cli [--tier A]
        [--stage-dir DIR] [--out report.json] [--skip-stage]

For every staged store of the connector it runs both readers through the
tolerant driver (L1: the store's own root; L2: all of the connector's
roots in one scan, plus a second full run whose record must equal the
first — the spec's idempotence requirement), builds the canonical parity
records, diffs them under the registered adjudications, and emits a
verdict per store with segmented timings.

The checked-in stage is used by default. Set ``MASH_PARITY_STAGE`` to read
another preserved stage, or pass ``--stage-dir`` to restage an external
directory. Pass ``--skip-stage`` to read an existing stage at that path.
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

from mash.connectors.registry import ConnectorSpec
from mash.connectors.registry import load as load_connectors

from .driver import run_reader
from .record import build_record
from .stage import DEFAULT_STAGE_DIR, parity_stage_dir, stage_all
from .verdict import judge


def _worktree() -> Path:
    # connector-sdk/parity/run.py -> the product checkout is two levels up.
    return Path(__file__).resolve().parents[2]


def _argv(
    worktree: Path,
    spec: ConnectorSpec,
    side: str,
    rust_provider: str,
    rust_bin: str | None,
) -> list[str]:
    if side == "rust":
        binary = rust_bin or str(worktree / "target/debug/mash-agent-connector")
        return [binary, rust_provider]
    python = worktree / "connector-sdk/.venv/bin/python"
    return [str(python), "-m", spec.module]


def _run_store(
    worktree: Path,
    stage_dir: Path,
    spec: ConnectorSpec,
    entry: dict,
) -> dict:
    root = stage_dir / entry["root"]
    stage_prefix = str(stage_dir)
    results: dict[str, object] = {"store": entry["name"], "root": entry["root"]}
    records: dict[str, dict] = {}
    for side in ("rust", "python"):
        argv = _argv(
            worktree, spec, side, entry["rust_provider"], entry.get("rust_bin")
        )
        first = run_reader(argv, [root])
        second = run_reader(argv, [root])
        record = build_record(spec.name, entry["name"], first, stage_prefix)
        repeat = build_record(spec.name, entry["name"], second, stage_prefix)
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
    specs = load_connectors()
    parser.add_argument("--connector", required=True, choices=sorted(specs))
    parser.add_argument("--tier", default="A", choices=["A"])
    parser.add_argument("--stage-dir", type=Path)
    parser.add_argument("--out", type=Path, default=None)
    parser.add_argument("--skip-stage", action="store_true")
    args = parser.parse_args()

    worktree = _worktree()
    stage_dir = args.stage_dir if args.stage_dir is not None else parity_stage_dir()
    started = time.monotonic()
    if (
        args.stage_dir is None
        or args.skip_stage
        or stage_dir.resolve() == DEFAULT_STAGE_DIR.resolve()
    ):
        entries = json.loads((stage_dir / "manifest.json").read_text())
    else:
        entries = stage_all(worktree, stage_dir)
    stage_seconds = time.monotonic() - started
    selected = [entry for entry in entries if entry["connector"] == args.connector]
    if not selected:
        print(
            f"error: no staged stores for connector {args.connector!r}",
            file=sys.stderr,
        )
        return 2
    stores = [
        _run_store(worktree, stage_dir, specs[args.connector], entry)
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
