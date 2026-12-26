#!/usr/bin/env python3
"""Keep every workspace crate in the Cranelift aliases.

`tools/AGENTS.md` states the rule: "A new workspace crate must be added to
the Cranelift aliases in `.cargo/config.toml`." The aliases are
`build-clif`, `run-clif` and `test-clif`; each must name every workspace
package (the root package and every workspace member) exactly, so a crate
added to the workspace cannot silently fall back to LLVM development
builds, and a removed crate cannot leave a stale alias entry behind.

    python3 tools/check_cranelift_aliases.py
"""

from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ALIASES = ("build-clif", "run-clif", "test-clif")
ENTRY = re.compile(r"profile\.dev\.package\.([A-Za-z0-9_-]+)\.codegen-backend")
ADVICE = (
    "add the crate to the build-clif, run-clif and test-clif aliases in "
    ".cargo/config.toml (tools/AGENTS.md: a new workspace crate must be "
    "added to the Cranelift aliases)"
)


def workspace_packages(root_manifest: dict, member_manifests: dict) -> set[str]:
    """Package names of the root package and every workspace member.

    `member_manifests` maps each entry of the root manifest's
    `workspace.members` list to that member's parsed manifest.
    """
    names = {root_manifest["package"]["name"]}
    for member in root_manifest.get("workspace", {}).get("members", []):
        names.add(member_manifests[member]["package"]["name"])
    return names


def alias_packages(config: dict) -> dict[str, set[str]]:
    """Alias name to the packages it gives the Cranelift backend to."""
    found = {}
    for alias in ALIASES:
        args = config.get("alias", {}).get(alias, [])
        found[alias] = set(ENTRY.findall(" ".join(args)))
    return found


def check(workspace: set[str], aliases: dict[str, set[str]]) -> list[str]:
    problems = []
    for alias in ALIASES:
        named = aliases.get(alias, set())
        for name in sorted(workspace - named):
            problems.append(f"{alias} does not name {name}; {ADVICE}")
        for name in sorted(named - workspace):
            problems.append(
                f"{alias} names {name}, which is not a workspace package; "
                "remove the stale Cranelift alias entry"
            )
    return problems


def load(root: Path) -> tuple[set[str], dict[str, set[str]]]:
    root_manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    members = {}
    for member in root_manifest.get("workspace", {}).get("members", []):
        members[member] = tomllib.loads(
            (root / member / "Cargo.toml").read_text(encoding="utf-8")
        )
    config = tomllib.loads((root / ".cargo/config.toml").read_text(encoding="utf-8"))
    return workspace_packages(root_manifest, members), alias_packages(config)


def main() -> int:
    try:
        workspace, aliases = load(ROOT)
    except (OSError, ValueError, KeyError) as error:
        print(f"cranelift aliases: cannot inspect the workspace: {error}", file=sys.stderr)
        return 2
    problems = check(workspace, aliases)
    for problem in problems:
        print(problem)
    if problems:
        return 1
    print(
        f"All {len(workspace)} workspace packages are named by the "
        f"{', '.join(ALIASES)} aliases."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
