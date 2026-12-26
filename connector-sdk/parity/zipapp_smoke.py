"""Smoke the packaged zipapp against the Rust reader on staged stores.

Not part of the parity suite: a packaging check. For each staged store
it drives the Rust binary and the built ``mash-agent-connector-py``
(under the packaged manifest's argument names, so the combined Codex
and Copilot servers are exercised) and judges the records with the
parity adjudications of the store's own connector.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

from parity.driver import run_reader
from parity.record import build_record
from parity.stage import parity_stage_dir, stage_for_reading
from parity.verdict import judge

WORKTREE = Path(__file__).resolve().parents[2]
ZIPAPP = "/tmp/mash-agent-connector-py"
RUST = str(WORKTREE / "target/debug/mash-agent-connector")

# Staged connector name -> the argument the packaged manifest passes.
PACKAGED_NAME = {
    "codex-rollouts": "codex",
    "codex-store": "codex",
    "copilot-cli": "copilot",
    "copilot-chat": "copilot",
    "claude": "claude",
    "grok": "grok",
    "grok-build": "grok-build",
    "antigravity": "antigravity",
    "opencode": "opencode",
}


def _smoke(stage_dir: Path) -> int:
    manifest = json.loads((stage_dir / "manifest.json").read_text())
    failures = 0
    for entry in manifest:
        name = entry["connector"]
        if name not in PACKAGED_NAME:
            continue
        root = stage_dir / entry["root"]
        rust = run_reader([RUST, entry["rust_provider"]], [root])
        packed = run_reader([ZIPAPP, PACKAGED_NAME[name]], [root])
        verdict = judge(
            build_record(name, entry["name"], rust, str(stage_dir)),
            build_record(name, entry["name"], packed, str(stage_dir)),
        ).as_dict()
        print(f"{name} via '{PACKAGED_NAME[name]}': {verdict['verdict']}")
        if verdict["verdict"] != "PASS":
            failures += 1
            print(json.dumps(verdict["diffs"][:3], indent=2))
    return 1 if failures else 0


def main() -> int:
    with stage_for_reading(parity_stage_dir()) as stage_dir:
        return _smoke(stage_dir)


if __name__ == "__main__":
    sys.exit(main())
