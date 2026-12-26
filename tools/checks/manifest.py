"""The structural checks, described once.

This table is the one place that says which structural checks exist,
which script implements each, what fix to name when one fails, and which
changed files call for it. `tools/checks/run.py` (the `just checks` entry
point) consumes it for both its full and its changed-file runs, and
`tools/pre-push.sh` delegates to that runner for the checks it does not
run inline, so the selection rules are not written a second time in
shell. Each check's logic stays in its own `tools/check_*.py` script,
invoked here, never reimplemented.
"""

from __future__ import annotations

import re
from dataclasses import dataclass


@dataclass(frozen=True)
class Check:
    name: str
    script: str
    fix: str
    # Extended regex a changed path must match for this check to be
    # selected in a changed-file run; None means the check judges the
    # whole tree, so any changed file selects it.
    trigger: str | None
    # Whether the check takes `--against REV` (growth / pin history).
    takes_against: bool = False


CHECKS = (
    Check(
        "architecture",
        "tools/check_architecture.py",
        "rerun python3 tools/check_architecture.py (just architecture-check); "
        "refresh a stale crate map with --write",
        r"(^|/)Cargo\.toml$|^docs/internal/(crate-map|architecture|insights-flow|mashy-flow)\.md$",
    ),
    Check(
        "cranelift-aliases",
        "tools/check_cranelift_aliases.py",
        "add the new crate to the build-clif, run-clif and test-clif "
        "aliases in .cargo/config.toml",
        r"(^|/)Cargo\.toml$|^\.cargo/config\.toml$",
    ),
    Check(
        "migration-pins",
        "tools/check_migration_pins.py",
        "restore the released migration and put the change in a new one; "
        "pin a new migration by appending its sha384sum line",
        r"^crates/mash-history/(migrations/|released-migrations\.sha384$)",
        takes_against=True,
    ),
    Check(
        "file-lines",
        "tools/check_file_lines.py",
        "split the file along a real responsibility, or write the growth "
        "review the message names; rerun python3 tools/check_file_lines.py",
        r"\.(rs|ts|svelte|py)$|^tools/(file-lines-baseline\.txt|file-reviews/)",
        takes_against=True,
    ),
    Check(
        "css-budget",
        "tools/check_css_budget.py",
        "use Tailwind utilities or the component's scoped styles (token "
        "roles only) instead of global CSS; after removing CSS run "
        "python3 tools/check_css_budget.py --update",
        r"\.css$|^tools/(css-budget\.json|check_css_budget\.py)$",
    ),
    Check(
        "agent-guides",
        "tools/check_agent_guides.py",
        "keep the root guide short and link each scoped guide; rerun "
        "python3 tools/check_agent_guides.py",
        r"(^|/)(AGENTS|CLAUDE)\.md$",
    ),
    Check(
        "seams",
        "tools/check_seams.py",
        "own the path from exactly one seam in seams.yaml; rerun "
        "python3 tools/check_seams.py (just seams-check)",
        # The seams lint judges coverage of every tracked path, so a
        # change anywhere can break it: any changed file selects it.
        None,
    ),
)

BY_NAME = {check.name: check for check in CHECKS}

# A change to the entry point itself, or to a check's own script, selects
# that check: its selection or behaviour may have changed.
ENTRY_POINT = re.compile(r"^tools/checks/")


def select(files: list[str], only: list[str] | None = None) -> list[Check]:
    """The checks a set of changed files calls for, in manifest order.

    With `only`, exactly those checks, in manifest order. A check is
    otherwise selected when a changed file matches its trigger, when the
    change touches the entry point, or when it touches the check's own
    script.
    """
    if only is not None:
        wanted = set(only)
        return [check for check in CHECKS if check.name in wanted]
    selected = []
    for check in CHECKS:
        for path in files:
            if (
                ENTRY_POINT.match(path)
                or path == check.script
                or check.trigger is None
                or re.search(check.trigger, path)
            ):
                selected.append(check)
                break
    return selected
