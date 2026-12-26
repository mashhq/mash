"""Python-side Tier A staging for the codex-store live shapes (F2).

The Rust staging test that built the DB-shaped Tier A stores was retired
with the Rust readers, and ``stage.py`` documents staging new DB stores as
a Python-side follow-on. This module is that follow-on for the three
live-store shapes the F2 diagnosis found aborting or silently truncating
real Codex rereads (factory ``orgkit/run-1/ragabond-f2-diagnosis-2026-12-26.md``):

- single messages whose canonical text exceeds 4 MiB — the three real
  items were a 13,616,964-byte file-change diff, a 4,561,317-byte
  file-change diff, and a 5,190,902-byte command-execution output;
- a thread with 77,368 messages (past the old 65,537-row staging cutoff);
- a thread with 104,159 messages (past the old SDK 100k serve cap).

The store is built in the exact layout of the staged fixture store
(``thread_history_1.sqlite`` + sibling ``state_5.sqlite``, ``paginated``
history mode), with item bodies in the app-server ``ThreadItem`` shapes
the reader normalises. Sizes below are payload byte counts; the
canonical message text is the payload plus its JSON envelope, so every
big message lands above the payload size.
"""

from __future__ import annotations

import json
import sqlite3
from pathlib import Path

BIG_DIFF_BYTES = 13_616_964
SMALL_DIFF_BYTES = 4_561_317
BIG_OUTPUT_BYTES = 5_190_902
MANY_65K_MESSAGES = 77_368
MANY_100K_MESSAGES = 104_159

THREAD_BIG_DIFF = "live-big-file-change"
THREAD_BIG_OUTPUT = "live-big-command-output"
THREAD_SMALL_DIFF = "live-small-file-change"
THREAD_MANY_65K = "live-many-65k"
THREAD_MANY_100K = "live-many-100k"

_HISTORY_SCHEMA = """
CREATE TABLE thread_items(thread_id TEXT,turn_id TEXT,item_id TEXT,
    rollout_ordinal INTEGER,created_at_ms INTEGER,item_json TEXT);
CREATE TABLE thread_realtime_items(thread_id TEXT,item_id TEXT,
    rollout_ordinal INTEGER,created_at_ms INTEGER,item_json TEXT);
"""

_STATE_SCHEMA = """
CREATE TABLE threads(id TEXT PRIMARY KEY,title TEXT,cwd TEXT,
    git_origin_url TEXT,created_at INTEGER,updated_at INTEGER,
    created_at_ms INTEGER,updated_at_ms INTEGER,rollout_path TEXT,
    history_mode TEXT);
"""


def _payload(marker: str, size: int) -> str:
    """A deterministic payload of exactly ``size`` bytes (ASCII only)."""
    block = (marker + "x" * 1023 + "\n") * (size // 1025 + 1)
    return block[:size]


def _items(thread: str) -> list[tuple[str, str, str, int, int, str]]:
    """(thread_id, turn_id, item_id, ordinal, created_at_ms, item_json)."""
    rows: list[tuple[str, str, str, int, int, str]] = []

    def add(item_id: str, body: dict) -> None:
        ordinal = len(rows)
        rows.append(
            (thread, "turn-1", item_id, ordinal, 1_000 + ordinal, json.dumps(body))
        )

    if thread == THREAD_BIG_DIFF:
        add(
            "u1",
            {
                "type": "userMessage",
                "id": "u1",
                "content": [{"type": "text", "text": "apply the big change"}],
            },
        )
        add(
            "fc1",
            {
                "type": "fileChange",
                "id": "fc1",
                "status": "completed",
                "changes": [
                    {"path": "src/big.py", "diff": _payload("d", BIG_DIFF_BYTES)}
                ],
            },
        )
        add("a1", {"type": "agentMessage", "id": "a1", "text": "done"})
    elif thread == THREAD_BIG_OUTPUT:
        add(
            "u1",
            {
                "type": "userMessage",
                "id": "u1",
                "content": [{"type": "text", "text": "show the log"}],
            },
        )
        add(
            "ce1",
            {
                "type": "commandExecution",
                "id": "ce1",
                "command": "cat big.log",
                "status": "completed",
                "aggregatedOutput": _payload("o", BIG_OUTPUT_BYTES),
            },
        )
    elif thread == THREAD_SMALL_DIFF:
        add(
            "fc1",
            {
                "type": "fileChange",
                "id": "fc1",
                "status": "completed",
                "changes": [
                    {"path": "src/mid.py", "diff": _payload("s", SMALL_DIFF_BYTES)}
                ],
            },
        )
    elif thread in (THREAD_MANY_65K, THREAD_MANY_100K):
        count = MANY_65K_MESSAGES if thread == THREAD_MANY_65K else MANY_100K_MESSAGES
        for ordinal in range(count):
            rows.append(
                (
                    thread,
                    "turn-1",
                    f"m{ordinal}",
                    ordinal,
                    1_000 + ordinal,
                    json.dumps(
                        {
                            "type": "agentMessage",
                            "id": f"m{ordinal}",
                            "text": f"message {ordinal}",
                        }
                    ),
                )
            )
    else:  # pragma: no cover - guard against typos in THREADS
        raise ValueError(f"unknown thread {thread!r}")
    return rows


THREADS = (
    THREAD_BIG_DIFF,
    THREAD_BIG_OUTPUT,
    THREAD_SMALL_DIFF,
    THREAD_MANY_65K,
    THREAD_MANY_100K,
)

# Expected emitted message counts per thread once read.
EXPECTED_MESSAGES = {
    THREAD_BIG_DIFF: 3,
    THREAD_BIG_OUTPUT: 2,
    THREAD_SMALL_DIFF: 1,
    THREAD_MANY_65K: MANY_65K_MESSAGES,
    THREAD_MANY_100K: MANY_100K_MESSAGES,
}


def stage_live_shapes(root: Path) -> Path:
    """Build the live-shapes codex store under ``root`` and return ``root``."""
    root.mkdir(parents=True, exist_ok=True)
    history = sqlite3.connect(root / "thread_history_1.sqlite")
    try:
        history.executescript(_HISTORY_SCHEMA)
        for thread in THREADS:
            history.executemany(
                "INSERT INTO thread_items VALUES (?,?,?,?,?,?)", _items(thread)
            )
        history.commit()
    finally:
        history.close()
    state = sqlite3.connect(root / "state_5.sqlite")
    try:
        state.executescript(_STATE_SCHEMA)
        for index, thread in enumerate(THREADS):
            state.execute(
                "INSERT INTO threads VALUES (?,?,?,?,?,?,?,?,?,?)",
                (
                    thread,
                    f"Live shape {thread}",
                    "/repo",
                    "https://example.test/repo",
                    1 + index,
                    2 + index,
                    1_000 * (1 + index),
                    1_000 * (2 + index),
                    str(root / "rollout.jsonl"),
                    "paginated",
                ),
            )
        state.commit()
    finally:
        state.close()
    return root
