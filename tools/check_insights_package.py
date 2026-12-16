#!/usr/bin/env python3
"""Check that `mash` embeds exactly the Insights package in `insights/`.

`crates/mash-stack/src/native/insights/source.rs` lists every file of the package by
hand: its project file, its lock and each file under `insights/src` except
bytecode caches. The Rust test `the_embedded_package_is_the_one_in_the_repository`
compares the list with the tree; this does the same comparison by reading the
list as text, so a forgotten new module is caught without building Rust.

    python3 tools/check_insights_package.py [ROOT]
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

SOURCE = Path("crates/mash-stack/src/native/insights/source.rs")
PACKAGE = Path("insights")
# The include path is relative to source.rs, five directories below the root.
INCLUDE_PREFIX = "../../../../../insights/"
ENTRY = re.compile(r'\(\s*"([^"]+)",\s*include_str!\(\s*"([^"]+)"\s*\)\s*,?\s*\)')


def expected_files(root: Path) -> set[str]:
    """The package's files as the Rust test finds them."""
    package = root / PACKAGE
    found = {"pyproject.toml", "uv.lock"}
    for path in (package / "src").rglob("*"):
        if path.is_dir() or "__pycache__" in path.parts or path.suffix == ".pyc":
            continue
        found.add(path.relative_to(package).as_posix())
    return found


def problems(root: Path) -> list[str]:
    """What differs between the list in source.rs and the package on disk."""
    text = (root / SOURCE).read_text(encoding="utf-8")
    entries = ENTRY.findall(text)
    listed = [name for name, _ in entries]
    found: list[str] = []
    expected = expected_files(root)
    found.extend(f"not listed: {name}" for name in sorted(expected - set(listed)))
    found.extend(
        f"listed but not in insights/: {name}"
        for name in sorted(set(listed) - expected)
    )
    found.extend(
        f"listed twice: {name}"
        for name in sorted({n for n in listed if listed.count(n) > 1})
    )
    found.extend(
        f"{name} includes {include}, not {INCLUDE_PREFIX}{name}"
        for name, include in entries
        if include != INCLUDE_PREFIX + name
    )
    return found


def main(arguments: list[str]) -> int:
    root = Path(arguments[0]) if arguments else Path()
    found = problems(root)
    if not found:
        return 0
    for problem in found:
        print(f"{SOURCE}: {problem}")
    print(
        f"Update the FILES list in {SOURCE} to match insights/ (src, pyproject.toml, uv.lock)."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
