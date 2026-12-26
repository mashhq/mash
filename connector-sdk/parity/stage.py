"""Tier A staging: DB-shaped stores from the Rust builders, file fixtures
copied into session-shaped roots, one merged manifest.

The DB-shaped stores come from a `#[cfg(test)]` staging test inside
`crates/mash-ingest` (``parity_staging.rs``) so both readers parse stores
built by the very builders the Rust tests use. File-shaped fixtures are
already files in ``fixtures/``; staging only places them under roots shaped
like the real ones.
"""

from __future__ import annotations

import json
import shutil
import subprocess
from pathlib import Path

FILE_FIXTURES: tuple[dict, ...] = (
    {
        "connector": "claude",
        "name": "fixture",
        "root": "claude/projects",
        "rust_provider": "claude-code",
        "files": (
            (
                "claude-native-tools-2.1.296.jsonl",
                "claude/projects/-work-cbioportal/11111111-2222-3333-4444-555555555555.jsonl",
            ),
        ),
    },
    {
        "connector": "codex-rollouts",
        "name": "tools",
        "root": "codex-rollout-tools/sessions",
        "rust_provider": "codex",
        "files": (
            (
                "codex-native-tools-0.160.1.jsonl",
                "codex-rollout-tools/sessions/rollout-2026-09-30T10-00-00-0199e2b4-7c1d-7e2f-8a3b-4c5d6e7f8a9b.jsonl",
            ),
        ),
    },
    {
        "connector": "codex-rollouts",
        "name": "migration",
        "root": "codex-rollout-migration/sessions",
        "rust_provider": "codex",
        "files": (
            (
                "codex-native-migration-0.159.2.jsonl",
                "codex-rollout-migration/sessions/rollout-2026-09-30T10-00-00-0199e2b4-7c1d-7e2f-8a3b-4c5d6e7f8a9b.jsonl",
            ),
        ),
    },
    {
        "connector": "codex-rollouts",
        "name": "lifecycle",
        "root": "codex-rollout-lifecycle/sessions",
        "rust_provider": "codex",
        "files": (
            (
                "codex-native-lifecycle-only-0.159.2.jsonl",
                "codex-rollout-lifecycle/sessions/rollout-2026-09-30T10-00-00-0199e2b4-7c1d-7e2f-8a3b-4c5d6e7f8a9b.jsonl",
            ),
        ),
    },
)


def stage_all(worktree: Path, stage_dir: Path) -> list[dict]:
    """(Re)build the whole Tier A stage and return the merged manifest."""

    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True)
    environment = {"PARITY_STAGE_DIR": str(stage_dir)}
    import os

    subprocess.run(
        [
            "cargo",
            "test",
            "-p",
            "mash-ingest",
            "parity_staging::stage_tier_a",
            "--",
            "--nocapture",
        ],
        cwd=worktree,
        env={**os.environ, **environment},
        check=True,
        capture_output=True,
        text=True,
    )
    entries: list[dict] = json.loads((stage_dir / "rust-manifest.json").read_text())
    fixtures = worktree / "fixtures"
    for spec in FILE_FIXTURES:
        for source_name, destination in spec["files"]:
            target = stage_dir / destination
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(fixtures / source_name, target)
        entries.append(
            {
                "connector": spec["connector"],
                "name": spec["name"],
                "root": spec["root"],
                "rust_provider": spec["rust_provider"],
                "staged_by": "harness",
            }
        )
    entries.sort(key=lambda item: (item["connector"], item["name"]))
    (stage_dir / "manifest.json").write_text(json.dumps(entries, indent=2))
    return entries
