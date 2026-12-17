#!/usr/bin/env python3
"""Keep released PostgreSQL migrations exactly as they were released.

A history database records the SQLx checksum (SHA-384 of the file) of every
migration it applied and refuses to start when the build's file differs, so
an edit to a released migration, even to a comment, stops every service that
applied it. `crates/mash-history/released-migrations.sha384` pins each
migration in `sha384sum` format. Every migration must be pinned and match its
pin, and a pin is never changed or removed; with --against REV, the pins REV
had must still be there unchanged.

    python3 tools/check_migration_pins.py [--against REV]

A new migration is pinned by appending its line:

    (cd crates/mash-history/migrations && sha384sum 56_name.sql) >> crates/mash-history/released-migrations.sha384
"""

from __future__ import annotations

import argparse
import hashlib
import subprocess
import sys
from pathlib import Path

MIGRATIONS = Path("crates/mash-history/migrations")
PINS = Path("crates/mash-history/released-migrations.sha384")
ADVICE = (
    "Restore the released text and put the change in a new migration; "
    "pin a new migration by appending its sha384sum line to "
    f"{PINS} (docs/internal/development.md, Migrations)."
)


def parse(text: str) -> dict[str, str]:
    """File name to checksum, from `sha384sum` lines."""
    pins = {}
    for line in text.splitlines():
        if line.strip():
            checksum, name = line.split("  ", 1)
            pins[name] = checksum
    return pins


def problems(root: Path, earlier: dict[str, str] | None) -> list[str]:
    pins = parse((root / PINS).read_text(encoding="utf-8"))
    found = []
    files = sorted(path.name for path in (root / MIGRATIONS).glob("*.sql"))
    for name in files:
        actual = hashlib.sha384((root / MIGRATIONS / name).read_bytes()).hexdigest()
        if name not in pins:
            found.append(f"{name}: not pinned")
        elif pins[name] != actual:
            found.append(f"{name}: differs from its released checksum")
    for name in sorted(set(pins) - set(files)):
        found.append(
            f"{name}: pinned but missing; released migrations are never removed"
        )
    for name, checksum in sorted((earlier or {}).items()):
        if pins.get(name) != checksum:
            found.append(f"{name}: its pin changed or was removed")
    return found


def main() -> int:
    parser = argparse.ArgumentParser(description="Keep released PostgreSQL migrations unchanged.")
    parser.add_argument("--against", help="a revision whose pins must be kept")
    arguments = parser.parse_args()
    root = Path(
        subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
    )
    earlier = None
    if arguments.against:
        shown = subprocess.run(
            ["git", "show", f"{arguments.against}:{PINS.as_posix()}"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        # A revision from before the pins were introduced has none to keep.
        earlier = parse(shown.stdout) if shown.returncode == 0 else {}
    found = problems(root, earlier)
    for problem in found:
        print(f"{PINS.parent.as_posix()}/migrations/{problem}", file=sys.stderr)
    if found:
        print(ADVICE, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
