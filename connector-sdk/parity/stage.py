"""Locate the frozen Tier A stage or rebuild a separate working stage.

The DB-shaped stores were built by a `#[cfg(test)]` staging test inside
`crates/mash-ingest` (``parity_staging.rs``) so both readers parsed stores
built by the very builders the Rust tests used. That staging test was
retired with the Rust readers: when it is absent, staging preserves the
previously staged DB stores byte-for-byte (they are the frozen baseline
the Python readers are compared against) and restages only the
file-shaped fixtures. Staging new DB-shaped stores is a Python-side
follow-on. File-shaped fixtures are already files in ``fixtures/``;
staging only places them under roots shaped like the real ones.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
from collections.abc import Generator
from contextlib import contextmanager
from pathlib import Path

DEFAULT_STAGE_DIR = Path(__file__).resolve().parents[2] / "fixtures" / "parity-stage"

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


def parity_stage_dir() -> Path:
    """Return the checked-in stage path or the caller's environment override."""
    return Path(os.environ.get("MASH_PARITY_STAGE", str(DEFAULT_STAGE_DIR)))


@contextmanager
def stage_for_reading(stage_dir: Path) -> Generator[Path, None, None]:
    """Keep SQLite sidecar writes out of the checked-in stage."""
    if stage_dir.resolve() != DEFAULT_STAGE_DIR:
        yield stage_dir
        return

    with tempfile.TemporaryDirectory(prefix="parity-reader-") as temporary:
        copied = Path(temporary) / "stage"
        shutil.copytree(stage_dir, copied)
        yield copied


def stage_all(worktree: Path, stage_dir: Path) -> list[dict]:
    """(Re)build the whole Tier A stage and return the merged manifest."""
    # The Rust staging test was retired with the Rust readers. Preserve any
    # previously staged DB stores before the wipe so the frozen baseline
    # survives restaging of the file fixtures.
    preserved: list[dict] = []
    hold: Path | None = None
    old_manifest = stage_dir / "manifest.json"
    if old_manifest.exists():
        preserved = [
            entry
            for entry in json.loads(old_manifest.read_text())
            if entry.get("staged_by") != "harness"
        ]
    if preserved:
        hold = Path(tempfile.mkdtemp(prefix="parity-stage-hold-"))
        for entry in preserved:
            source = stage_dir / entry["root"]
            target = hold / entry["root"]
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(source, target)

    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True)
    environment = {"PARITY_STAGE_DIR": str(stage_dir)}
    staging = subprocess.run(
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
        check=False,
        capture_output=True,
        text=True,
    )
    if staging.returncode == 0 and (stage_dir / "rust-manifest.json").exists():
        entries: list[dict] = json.loads((stage_dir / "rust-manifest.json").read_text())
    elif preserved and hold is not None:
        print(
            "note: Rust parity staging is retired; reusing the preserved "
            "DB-shaped stores as the frozen baseline",
            flush=True,
        )
        for entry in preserved:
            source = hold / entry["root"]
            target = stage_dir / entry["root"]
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copytree(source, target)
        shutil.rmtree(hold)
        entries = list(preserved)
    else:
        raise RuntimeError(
            "Tier A DB-store staging is unavailable: the Rust staging test "
            "was retired with the Rust readers and no preserved stage "
            "exists. Stage the DB stores from the Python side first."
        )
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
    _resolve_grok_build_reader(worktree, entries)
    entries.sort(key=lambda item: (item["connector"], item["name"]))
    (stage_dir / "manifest.json").write_text(json.dumps(entries, indent=2))
    return entries


def _answers_to_grok(binary: Path) -> bool:
    """A reader binary that knows the grok provider exits 0 on empty input
    (clean EOF at the first frame); an unknown provider is refused up front."""

    import subprocess

    try:
        result = subprocess.run(
            [str(binary), "grok"],
            input=b"",
            capture_output=True,
            timeout=30,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return result.returncode == 0


def _resolve_grok_build_reader(worktree: Path, entries: list[dict]) -> None:
    """Point the grok-build entry at a Rust reader that can read its store.

    The TG-008 fix teaches the Cursor family the session.sqlite layout;
    until it lands in this tree, this tree's own binary still refuses the
    grok provider, so the baseline is the fixed binary built in the
    TG-008 worktree. If neither binary answers, the entry is dropped
    with a warning rather than staged against a reader that cannot see
    the store - a parity verdict requires a baseline that can read.
    """

    import sys

    entry = next((item for item in entries if item["connector"] == "grok-build"), None)
    if entry is None:
        return
    own = worktree / "target/debug/mash-agent-connector"
    if own.exists() and _answers_to_grok(own):
        return
    fixed = worktree.parent / "tg008-grok/target/debug/mash-agent-connector"
    if fixed.exists() and _answers_to_grok(fixed):
        entry["rust_bin"] = str(fixed)
        return
    entries.remove(entry)
    print(
        "warning: no grok-capable Rust reader found; "
        "the grok-build Tier A store was not staged",
        file=sys.stderr,
    )
