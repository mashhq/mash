#!/usr/bin/env python3
"""Run the structural checks from one place: `just checks`.

    python3 -B tools/checks/run.py                  the full set
    python3 -B tools/checks/run.py architecture     only the named checks
    python3 -B tools/checks/run.py --changed [--against REV]
        the checks the files changed since REV (default origin/main)
        call for, judging the commit, like tools/pre-push.sh
    python3 -B tools/checks/run.py --changed --worktree [--against REV]
        the same selection, for the files on disk, committed or not
    python3 -B tools/checks/run.py --files-from FILE [--against REV]
        the same selection, for the paths listed in FILE (`-` is stdin);
        this is how tools/pre-push.sh delegates to this entry point
    python3 -B tools/checks/run.py --list           the set, without running

Which checks exist, which script implements each and which changed
files select it are declared once in tools/checks/manifest.py; this
runner only invokes those scripts, it reimplements none of them. In a
changed-file run a selected check whose script is missing is a skip
with a note (a partial checkout, like the pre-push test fixture, is not
a failure); in a full run it is a failure.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

try:
    from .manifest import BY_NAME, CHECKS, Check, select
except ImportError:  # run as a script, not as a package module
    from manifest import BY_NAME, CHECKS, Check, select

ROOT = Path(__file__).resolve().parents[2]


def build_invocation(check: Check, against: str | None) -> list[str]:
    """The command that runs one check, from the repository root."""
    argv = [sys.executable, "-B", check.script]
    if against and check.takes_against:
        argv += ["--against", against]
    return argv


def changed_files(base: str, head: str, worktree: bool) -> tuple[list[str], str | None]:
    """Changed, still existing files since BASE and HEAD diverged.

    Mirrors tools/pre-push.sh: the fork point is the growth base the
    `--against` checks are measured from.
    """
    def git(*args: str) -> str:
        return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()

    fork = git("merge-base", base, head) if not worktree else None
    if worktree:
        fork = git("merge-base", base, "HEAD")
        diff = git("diff", "--name-only", "--diff-filter=ACMR", fork)
    else:
        diff = git("diff", "--name-only", "--diff-filter=ACMR", fork, head)
    return (diff.splitlines() if diff else []), fork


def run(checks: list[Check], against: str | None, scoped: bool) -> int:
    failures: list[Check] = []
    notes: list[str] = []
    ran = 0
    for check in checks:
        if not (ROOT / check.script).is_file():
            if scoped:
                print(f"skip  {check.name}: {check.script} is not in this checkout")
                notes.append(check.name)
                continue
            print(f"FAIL  {check.name}: {check.script} is missing")
            failures.append(check)
            continue
        ran += 1
        result = subprocess.run(
            build_invocation(check, against), cwd=ROOT, capture_output=True, text=True
        )
        if result.returncode == 0:
            print(f"ok    {check.name}")
        else:
            print(f"FAIL  {check.name}")
            output = (result.stdout + result.stderr).strip().splitlines()
            for line in output[-25:]:
                print(f"      {line}")
            failures.append(check)
    if failures:
        print()
        for check in failures:
            print(f"checks FAILED  {check.name}  ->  fix: {check.fix}", file=sys.stderr)
        print(
            f"checks: {len(failures)} of {ran} checks failed",
            file=sys.stderr,
        )
        return 1
    suffix = f" ({len(notes)} skipped)" if notes else ""
    print(f"checks: {ran} checks passed{suffix}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("names", nargs="*", help="only these checks (default: the full set)")
    parser.add_argument("--only", help="comma-separated check names, as an alternative to positionals")
    parser.add_argument("--changed", action="store_true", help="select by the files changed since --against")
    parser.add_argument("--worktree", action="store_true", help="with --changed, judge the files on disk")
    parser.add_argument("--against", metavar="REV", help="the revision changes are measured from (default origin/main for --changed; forwarded to the checks that take it)")
    parser.add_argument("--files-from", metavar="FILE", help="select by the paths listed in FILE (`-` is stdin)")
    parser.add_argument("--list", action="store_true", help="list the selected checks and stop")
    args = parser.parse_args(argv)

    only = args.names or (
        [name.strip() for name in args.only.split(",") if name.strip()] if args.only else None
    )
    unknown = [name for name in only or [] if name not in BY_NAME]
    if unknown:
        print(f"checks: unknown check(s): {', '.join(unknown)}", file=sys.stderr)
        return 2

    against = args.against
    if args.files_from:
        text = sys.stdin.read() if args.files_from == "-" else Path(args.files_from).read_text(encoding="utf-8")
        files = [line.strip() for line in text.splitlines() if line.strip()]
        checks = select(files, only)
        scoped = True
    elif args.changed:
        base = args.against or "origin/main"
        try:
            files, fork = changed_files(base, "HEAD", args.worktree)
        except (OSError, subprocess.CalledProcessError) as error:
            print(f"checks: cannot list changed files: {error}", file=sys.stderr)
            return 2
        against = fork or args.against
        checks = select(files, only)
        scoped = True
        if not files:
            print("checks: no changed files to check")
            return 0
    else:
        checks = select([], only) if only is not None else list(CHECKS)
        scoped = False

    if args.list:
        for check in checks:
            print(f"{check.name}\t{check.script}")
        return 0
    if not checks:
        print("checks: none of the structural checks covers the changed files")
        return 0
    return run(checks, against, scoped)


if __name__ == "__main__":
    raise SystemExit(main())
