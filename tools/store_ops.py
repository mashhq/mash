#!/usr/bin/env python3
"""Executors for per-store data operations (seam S12, store-data-ops).

Design input #4 graded per-store data operations (backfill / reindex /
reread) lane-safe *conditional* on three pieces of machinery existing.
This tool is that machinery, deliberately small and file-based so any
lane, kit routine or human can drive it the same way:

* `lock` — one lane per (store, host) at a time. Locks are JSON records
  in a host-level directory (default `$XDG_STATE_HOME/ragabond/store-locks`,
  else `~/.local/state/ragabond/store-locks`; override with
  `MASH_STORE_LOCKS_DIR`). Acquisition is an atomic O_EXCL create; a lock
  older than its TTL is stale and may be reclaimed, and the reclaim is
  printed, never silent. Only the recorded holder may release a lock.
* `scope` — the `ops://stores/<id>` scope form, checked mechanically:
  `scope check` validates scope strings, `scope covers` decides whether a
  scope covers a concrete store id. Lane plans name stores in this form
  and the seam lint expands them as write sets.
* `probe known-content` — the coverage check's probe procedure as a verb:
  search a node for a phrase known to live in one specific chat and pass
  only when that chat is among the results. This is the verify every
  store-data-ops lane names (`probe:known-content` in seams.yaml).

Exit codes: 0 success, 1 probe/check failure, 2 usage or IO error,
3 lock held by someone else, 4 release by a non-holder.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from pathlib import Path

DEFAULT_TTL_SECONDS = 3600


# --- locks -------------------------------------------------------------------


def locks_dir() -> Path:
    override = os.environ.get("MASH_STORE_LOCKS_DIR")
    if override:
        return Path(override)
    state = os.environ.get("XDG_STATE_HOME")
    base = Path(state) if state else Path.home() / ".local" / "state"
    return base / "ragabond" / "store-locks"


def lock_path(directory: Path, store: str, host: str) -> Path:
    key = hashlib.sha256(f"{host}\0{store}".encode()).hexdigest()[:24]
    return directory / f"{key}.json"


def read_lock(path: Path) -> dict | None:
    try:
        record = json.loads(path.read_text())
    except (OSError, ValueError):
        return None
    return record if isinstance(record, dict) else None


def lock_expired(record: dict, now: float) -> bool:
    try:
        return now > float(record["acquired_at"]) + float(record["ttl_seconds"])
    except (KeyError, TypeError, ValueError):
        return True  # an unreadable record is treated as stale, never as held


def acquire_lock(store: str, host: str, holder: str, ttl: int) -> int:
    directory = locks_dir()
    directory.mkdir(parents=True, exist_ok=True)
    path = lock_path(directory, store, host)
    now = time.time()
    record = {"store": store, "host": host, "holder": holder, "acquired_at": now, "ttl_seconds": ttl, "pid": os.getpid()}
    for attempt in range(2):
        try:
            fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o644)
        except FileExistsError:
            existing = read_lock(path)
            if existing is not None and existing.get("holder") == holder:
                existing["acquired_at"] = now
                existing["ttl_seconds"] = ttl
                path.write_text(json.dumps(existing, indent=2) + "\n")
                print(f"lock refreshed: {store} on {host} by {holder}")
                return 0
            if existing is not None and not lock_expired(existing, now):
                print(
                    f"lock held: {store} on {host} by {existing.get('holder')} "
                    f"(acquired {int(now - float(existing['acquired_at']))}s ago, ttl {existing.get('ttl_seconds')}s)",
                    file=sys.stderr,
                )
                return 3
            print(f"reclaiming stale lock on {store} on {host} (was {existing and existing.get('holder')})")
            path.unlink(missing_ok=True)
            continue
        with os.fdopen(fd, "w") as handle:
            handle.write(json.dumps(record, indent=2) + "\n")
        print(f"lock acquired: {store} on {host} by {holder} (ttl {ttl}s)")
        return 0
    print(f"lock contended: {store} on {host}", file=sys.stderr)
    return 3


def release_lock(store: str, host: str, holder: str) -> int:
    path = lock_path(locks_dir(), store, host)
    existing = read_lock(path)
    if existing is None:
        print(f"no lock held on {store} on {host}")
        return 0
    if existing.get("holder") != holder:
        print(f"lock on {store} on {host} is held by {existing.get('holder')}, not {holder}", file=sys.stderr)
        return 4
    path.unlink(missing_ok=True)
    print(f"lock released: {store} on {host} by {holder}")
    return 0


def lock_status(store: str | None, host: str | None) -> int:
    directory = locks_dir()
    now = time.time()
    records = []
    if directory.exists():
        for path in sorted(directory.glob("*.json")):
            record = read_lock(path)
            if record is None:
                continue
            if store is not None and record.get("store") != store:
                continue
            if host is not None and record.get("host") != host:
                continue
            record = dict(record)
            record["age_seconds"] = int(now - float(record["acquired_at"]))
            record["expired"] = lock_expired(record, now)
            records.append(record)
    print(json.dumps(records, indent=2))
    return 0


# --- ops:// scopes -------------------------------------------------------------


def parse_scope(scope: str) -> str:
    """Return the store pattern of an ops://stores/<pattern> scope, or raise."""
    if not scope.startswith("ops://"):
        raise ValueError(f"not an ops:// scope: {scope!r}")
    parts = scope[len("ops://") :].split("/")
    if len(parts) != 2 or parts[0] != "stores" or not parts[1]:
        raise ValueError(f"scope must be ops://stores/<store-id or *>: {scope!r}")
    pattern = parts[1]
    if any(char.isspace() for char in pattern) or ".." in pattern:
        raise ValueError(f"store pattern must not contain whitespace or '..': {scope!r}")
    if "*" in pattern[:-1]:
        raise ValueError(f"'*' is only allowed as the final character: {scope!r}")
    return pattern


def scope_covers(scope: str, store: str) -> bool:
    pattern = parse_scope(scope)
    if pattern == "*":
        return True
    if pattern.endswith("*"):
        return store.startswith(pattern[:-1])
    return store == pattern


# --- known-content probe ---------------------------------------------------------


def probe_known_content(phrase: str, expect_chat: str, cli: str, config: str | None) -> int:
    command = [cli, "search", f'"{phrase}"', "--json", "--limit", "50"]
    if config:
        command += ["--config", config]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=120)
    except (OSError, subprocess.TimeoutExpired) as error:
        print(f"probe: could not run {cli}: {error}", file=sys.stderr)
        return 2
    if result.returncode != 0:
        print(f"probe: search failed: {result.stderr.strip()[:400]}", file=sys.stderr)
        return 2
    try:
        payload = json.loads(result.stdout)
    except ValueError:
        print("probe: search output was not JSON", file=sys.stderr)
        return 2
    chat_ids = [entry.get("chat_id") for entry in payload.get("results", []) if isinstance(entry, dict)]
    if expect_chat in chat_ids:
        print(f"probe PASS: {phrase!r} found in chat {expect_chat} ({len(chat_ids)} chats searched)")
        return 0
    print(f"probe FAIL: {phrase!r} not found in chat {expect_chat}; chats returned: {chat_ids[:10]}")
    return 1


# --- CLI ---------------------------------------------------------------------------


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)

    lock = commands.add_parser("lock", help="the per-(store, host) operation lock")
    lock_commands = lock.add_subparsers(dest="lock_command", required=True)
    for name in ("acquire", "release"):
        sub = lock_commands.add_parser(name)
        sub.add_argument("--store", required=True)
        sub.add_argument("--host", required=True)
        sub.add_argument("--holder", required=True)
        if name == "acquire":
            sub.add_argument("--ttl", type=int, default=DEFAULT_TTL_SECONDS)
    status = lock_commands.add_parser("status")
    status.add_argument("--store")
    status.add_argument("--host")

    scope = commands.add_parser("scope", help="ops:// scope checking")
    scope_commands = scope.add_subparsers(dest="scope_command", required=True)
    check = scope_commands.add_parser("check")
    check.add_argument("scopes", nargs="+")
    covers = scope_commands.add_parser("covers")
    covers.add_argument("scope")
    covers.add_argument("store")

    probe = commands.add_parser("probe", help="verification probes")
    probe_commands = probe.add_subparsers(dest="probe_command", required=True)
    known = probe_commands.add_parser("known-content")
    known.add_argument("--phrase", required=True)
    known.add_argument("--expect-chat", required=True)
    known.add_argument("--cli", default=os.environ.get("MASH_CLI", "mash"))
    known.add_argument("--config")

    args = parser.parse_args(argv)
    if args.command == "lock":
        if args.lock_command == "acquire":
            return acquire_lock(args.store, args.host, args.holder, args.ttl)
        if args.lock_command == "release":
            return release_lock(args.store, args.host, args.holder)
        return lock_status(args.store, args.host)
    if args.command == "scope":
        if args.scope_command == "check":
            for scope in args.scopes:
                try:
                    parse_scope(scope)
                except ValueError as error:
                    print(f"invalid scope: {error}", file=sys.stderr)
                    return 1
                print(f"ok: {scope}")
            return 0
        try:
            covered = scope_covers(args.scope, args.store)
        except ValueError as error:
            print(f"invalid scope: {error}", file=sys.stderr)
            return 1
        print(f"{args.scope} {'covers' if covered else 'does not cover'} {args.store}")
        return 0 if covered else 1
    if args.command == "probe" and args.probe_command == "known-content":
        return probe_known_content(args.phrase, args.expect_chat, args.cli, args.config)
    parser.print_help()
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
