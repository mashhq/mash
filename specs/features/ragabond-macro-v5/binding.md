/home/james/scratch/mash

# Binding — ragabond-macro-v5 (Migration step 0)

Recorded at build commissioning, Dec 24, 2026, from the build checkout.
This file is the build base: T-001 to T-004 of the approved tasks.

## T-001 — Build checkout and capture baseline (CP-001)

- `git rev-parse --show-toplevel` → `/home/james/scratch/mash`
- `git cat-file -t a88a61bca` → `commit`
- `git ls-files` count → 4650

The build target is the checkout above: it is the one that resolves
a88a61bca. The build worktree `~/org-live-run-5/build-worktree` (branch
`work/ragabond-macro-v5`) is checked out from it at a88a61bca.

Cycle 4 prototype baseline: the Cycle 4 prototype (design-worktree, base
a9a034a) is recorded as **reference, not target**.

## T-002 — Phosphor (CP-003)

Phosphor is present: `phosphor-svelte 3.1.1` in the dependency manifest
checked at `/home/james/scratch/mash/dashboard/package.json`. Nothing was
installed.

## T-003 — Capture preflight reconciliation

`captures-preflight.md` (filed unchanged beside this file) records **6
surface rows with HTTP 200**: Overview, Chats list, Search results,
Search no results, Chat, Graph. The Bondito panel has no separate route;
a separate Bondito interaction trace is present (Cycle 4's trace, 6 of 6
pages, both modes). The reconciled count is six rows plus a trace.
