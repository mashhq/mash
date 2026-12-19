import json
import sqlite3
import struct
from collections.abc import Generator
from pathlib import Path

import pytest
from click.testing import CliRunner
from mash import connector

from mash_hermes_engineer.cli import Reader, Revision, main, revision


@pytest.fixture
def profile(tmp_path: Path) -> Generator[tuple[Path, sqlite3.Connection]]:
    profile = tmp_path / "engineering"
    profile.mkdir()
    db = sqlite3.connect(profile / "state.db")
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA wal_autocheckpoint=0")
    db.executescript("""
        CREATE TABLE schema_version(version INTEGER);
        INSERT INTO schema_version VALUES(14);
        CREATE TABLE sessions(id TEXT PRIMARY KEY, source TEXT, title TEXT,
          system_prompt TEXT, cwd TEXT, parent_session_id TEXT, started_at REAL,
          ended_at REAL, end_reason TEXT);
        CREATE TABLE messages(id INTEGER PRIMARY KEY,session_id TEXT,role TEXT,
          content TEXT,tool_calls TEXT,tool_call_id TEXT,timestamp REAL,
          platform_message_id TEXT,observed INTEGER,active INTEGER);
        """)
    yield profile, db
    db.close()


def session(
    db: sqlite3.Connection,
    identity: str = "s",
    *,
    parent: str | None = None,
    started: float = 1,
    ended: float | None = None,
    reason: str | None = None,
) -> None:
    db.execute(
        "INSERT INTO sessions VALUES(?,?,?,?,?,?,?,?,?)",
        (
            identity,
            "slack",
            "Review",
            "Recorded system context",
            None,
            parent,
            started,
            ended,
            reason,
        ),
    )
    db.commit()


def message(
    db: sqlite3.Connection,
    identity: int,
    role: str,
    text: str | None,
    *,
    session: str = "s",
    calls: str | None = None,
    call: str | None = None,
    active: int = 1,
) -> None:
    db.execute(
        "INSERT INTO messages VALUES(?,?,?,?,?,?,?,?,?,?)",
        (identity, session, role, text, calls, call, identity / 1000, None, 0, active),
    )
    db.commit()


def transcript(
    profile: Path, keys: list[str], observed: Revision | None = None
) -> list[dict]:
    requests = [
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": [str(profile)]},
        {"type": "scan", "request_id": 1},
    ]
    stamp = revision(profile) if observed is None else observed
    for request_id, key in enumerate(keys, 2):
        requests.append(
            {
                "type": "read",
                "request_id": request_id,
                "source": stamp.observation(key).model_dump(),
            }
        )
    requests.append({"type": "stop"})
    requests_bytes = bytearray()
    frame = struct.Struct("<I")
    for request in requests:
        body = json.dumps(request).encode()
        requests_bytes.extend(frame.pack(len(body)))
        requests_bytes.extend(body)
    result = CliRunner().invoke(main, input=bytes(requests_bytes))
    assert result.exit_code == 0, result.exception
    assert result.stderr_bytes == b""
    events = []
    data = result.stdout_bytes
    while data:
        (size,) = frame.unpack_from(data)
        events.append(json.loads(data[frame.size : frame.size + size]))
        data = data[frame.size + size :]
    return events


def test_live_wal_tools_rewind_and_repeat_keep_exact_ids_and_order(
    profile: tuple[Path, sqlite3.Connection],
) -> None:
    path, db = profile
    session(db)
    message(db, 1, "session_meta", None)
    message(db, 2, "user", "Please inspect")
    calls = json.dumps(
        [
            {
                "id": "a",
                "type": "function",
                "function": {"name": "read", "arguments": '{"path":"a"}'},
            },
            {
                "id": "b",
                "type": "function",
                "function": {"name": "read", "arguments": "malformed input"},
            },
        ]
    )
    message(db, 3, "assistant", "I will inspect both", calls=calls)
    message(db, 4, "tool", "B first", call="b")
    message(db, 5, "assistant", "Rewound text", active=0)
    message(db, 6, "tool", "A second", call="a")
    assert (path / "state.db-wal").stat().st_size > 0
    first = transcript(path, ["s"])
    assert [event["type"] for event in first] == [
        "hello",
        "configured",
        "source",
        "scan_finished",
        "chat",
        "messages",
        "read_finished",
    ]
    assert first[4]["chat"]["id"] == "s"
    assert first[-1]["outcome"] == "complete"
    rows = first[5]["rows"]
    assert [row["id"] for row in rows] == [
        "session:system-prompt",
        "row:2",
        "row:3",
        "a:call",
        "b:call",
        "row:4",
        "row:6",
    ]
    assert rows[-2]["created_at"] == 4
    assert rows[-1]["created_at"] == 6
    assert rows[-1]["tools"]["tool_results"][0]["call_id"] == "a"
    assert rows[3]["tools"]["tool_calls"][0]["input"] == {"path": "a"}
    assert rows[4]["tools"]["tool_calls"][0]["input"] == "malformed input"
    assert rows[-1]["dialogue_text"] == ""
    assert not any("Rewound" in row["content"] for row in rows)
    assert transcript(path, ["s"]) == first
    observed = revision(path)
    db.execute("UPDATE messages SET content='Edited' WHERE id=2")
    db.commit()
    stale = transcript(path, ["s"], observed)[-1]
    assert stale == {"type": "failed", "request_id": 2, "reason": "source_changed"}
    updated = transcript(path, ["s"])[5]["rows"][1]
    assert updated["id"] == "row:2"
    assert updated["content"] == "Edited"


def test_compression_and_gateway_origin_do_not_invent_per_message_authors(
    profile: tuple[Path, sqlite3.Connection],
) -> None:
    path, db = profile
    session(db, "old", ended=5, reason="compression")
    session(db, "continued", parent="old", started=6)
    session(db, "branch", parent="old", started=4)
    message(db, 1, "user", "Hello", session="continued")
    index = path / "sessions"
    index.mkdir()
    (index / "sessions.json").write_text(
        json.dumps(
            {
                "thread": {
                    "session_id": "continued",
                    "origin": {
                        "platform": "slack",
                        "chat_id": "C1",
                        "chat_type": "thread",
                        "thread_id": "T1",
                        "user_id": "session-user",
                        "user_name": "Do not infer",
                    },
                }
            }
        )
    )
    events = transcript(path, ["old", "continued", "branch"])
    chats = {
        event["chat"]["id"]: event["chat"]
        for event in events
        if event["type"] == "chat"
    }
    origin = chats["continued"]["origin"]
    assert origin == {
        "platform": "slack",
        "conversation": "thread",
        "channel_id": "C1",
        "thread_id": "T1",
        "continued_from": "old",
    }
    assert "continued_from" not in chats["branch"]["origin"]
    assert all("subagent" not in value for value in chats.values())
    assert all(
        "source" not in row
        for event in events
        if event["type"] == "messages" and event["request_id"] == 3
        for row in event["rows"]
    )


def test_unsupported_row_does_not_publish_a_partial_chat(
    profile: tuple[Path, sqlite3.Connection],
) -> None:
    path, db = profile
    session(db)
    message(db, 1, "user", "Earlier good history")
    assert transcript(path, ["s"])[-1]["outcome"] == "complete"
    db.execute("UPDATE messages SET role='unknown-role' WHERE id=1")
    db.commit()
    events = transcript(path, ["s"])
    assert events[-1]["outcome"] == "incomplete"
    assert not any(event["type"] in {"chat", "messages"} for event in events)


def test_unsupported_schema_and_missing_database_are_never_created_or_migrated(
    profile: tuple[Path, sqlite3.Connection], tmp_path: Path
) -> None:
    path, db = profile
    db.execute("UPDATE schema_version SET version=13")
    db.commit()
    reader = Reader()
    with pytest.raises(connector.InvalidChat, match="could not read Hermes"):
        reader.discover((path,))
    assert db.execute("SELECT version FROM schema_version").fetchone()[0] == 13
    missing = tmp_path / "missing"
    missing.mkdir()
    with pytest.raises(FileNotFoundError):
        reader.discover((missing,))
    assert not (missing / "state.db").exists()
