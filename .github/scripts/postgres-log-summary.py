#!/usr/bin/env python3
"""Print what a failed PostgreSQL test step needs from the database's log.

Reads `docker logs` of the test database on standard input and prints, in
order, every entry about a slow or stopped statement: cancellations (with
the statement's first lines), lock waits, and slow statements with the plans
auto_explain wrote. The expected errors tests provoke on purpose are left
out, as are statements longer than a page; the whole log is uploaded as an
artifact beside this summary.

    docker logs mash-test-postgres 2>&1 | python3 .github/scripts/postgres-log-summary.py
"""

from __future__ import annotations

import re
import sys

ENTRY = re.compile(r"^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\.\d+ UTC \[\d+\] ")
WANTED = re.compile(
    r"canceling statement|still waiting|acquired \w+Lock|deadlock detected"
    r"|LOG:  duration: |terminating connection"
)
# How many lines of each kind of entry to keep: a plan in full up to a page,
# the statement a cancellation stopped only far enough to recognise it.
PLAN_LINES = 120
CONTEXT_LINES = 12


def entries(lines: list[str]) -> list[list[str]]:
    grouped: list[list[str]] = []
    for line in lines:
        if ENTRY.match(line) or not grouped:
            grouped.append([line])
        else:
            grouped[-1].append(line)
    return grouped


def main() -> int:
    grouped = entries(sys.stdin.read().splitlines())
    shown = 0
    for index, entry in enumerate(grouped):
        if not WANTED.search(entry[0]):
            continue
        limit = PLAN_LINES if "duration: " in entry[0] else CONTEXT_LINES
        print("\n".join(entry[:limit]))
        if len(entry) > limit:
            print(f"\t... {len(entry) - limit} more lines")
        # The STATEMENT or DETAIL entries that belong to it follow directly.
        for follower in grouped[index + 1 : index + 4]:
            if re.search(r"\] (STATEMENT|DETAIL|CONTEXT):", follower[0]):
                print("\n".join(follower[:CONTEXT_LINES]))
            else:
                break
        shown += 1
    print(f"-- {shown} slow, waiting or stopped statements in the database log")
    return 0


if __name__ == "__main__":
    sys.exit(main())
