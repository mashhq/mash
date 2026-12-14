import json
import sqlite3
from collections.abc import Generator
from pathlib import Path

import pytest
from click.testing import CliRunner

from mash_hermes_engineer.cli import export_profile, main
from mash_hermes_engineer.source import SourceError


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


def documents(inbox: Path) -> dict[str, dict]:
    result = {}
    for path in (inbox / "hermes-engineer").glob("*.json"):
        value = json.loads(path.read_bytes())
        result[value["header"]["chat"]["id"]] = value
    return result


def test_live_wal_tools_rewind_and_repeat_keep_exact_ids_and_order(
    profile: tuple[Path, sqlite3.Connection], tmp_path: Path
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
    inbox = tmp_path / "inbox"
    assert (path / "state.db-wal").stat().st_size > 0
    report = export_profile(path, inbox, "hermes-engineer")
    assert report.failures == []
    assert report.exported_chats == 1
    assert report.skipped_metadata_rows == 1
    first = documents(inbox)["s"]
    rows = first["messages"]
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
    assert export_profile(path, inbox, "hermes-engineer") == report
    assert documents(inbox)["s"] == first
    db.execute("UPDATE messages SET content='Edited' WHERE id=2")
    db.commit()
    export_profile(path, inbox, "hermes-engineer")
    assert documents(inbox)["s"]["messages"][1]["id"] == "row:2"
    assert documents(inbox)["s"]["messages"][1]["content"] == "Edited"


def test_compression_and_gateway_origin_do_not_invent_per_message_authors(
    profile: tuple[Path, sqlite3.Connection], tmp_path: Path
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
    inbox = tmp_path / "inbox"
    report = export_profile(path, inbox, "hermes-engineer")
    assert report.failures == []
    chats = documents(inbox)
    origin = chats["continued"]["header"]["chat"]["origin"]
    assert origin == {
        "platform": "slack",
        "conversation": "thread",
        "channel_id": "C1",
        "thread_id": "T1",
        "continued_from": "old",
    }
    assert "continued_from" not in chats["branch"]["header"]["chat"]["origin"]
    assert all("subagent" not in value["header"]["chat"] for value in chats.values())
    assert all("source" not in row for row in chats["continued"]["messages"])


def test_unsupported_row_keeps_previous_complete_export_and_reports_failure(
    profile: tuple[Path, sqlite3.Connection], tmp_path: Path
) -> None:
    path, db = profile
    session(db)
    message(db, 1, "user", "Earlier good history")
    inbox = tmp_path / "inbox"
    export_profile(path, inbox, "hermes-engineer")
    before = documents(inbox)
    db.execute("UPDATE messages SET role='unknown-role' WHERE id=1")
    db.commit()
    result = CliRunner().invoke(main, ["--profile", str(path), "--inbox", str(inbox)])
    assert result.exit_code == 1
    report = json.loads(result.output)
    assert report["exported_chats"] == 0
    assert report["failures"][0]["session"] == "s"
    assert "Earlier good history" not in result.output
    assert documents(inbox) == before


def test_unsupported_schema_and_missing_database_are_never_created_or_migrated(
    profile: tuple[Path, sqlite3.Connection], tmp_path: Path
) -> None:
    path, db = profile
    db.execute("UPDATE schema_version SET version=13")
    db.commit()
    inbox = tmp_path / "inbox"
    with pytest.raises(SourceError, match="schema 14"):
        export_profile(path, inbox, "hermes-engineer")
    assert db.execute("SELECT version FROM schema_version").fetchone()[0] == 13
    assert not inbox.exists()
    missing = tmp_path / "missing"
    missing.mkdir()
    with pytest.raises(sqlite3.OperationalError):
        export_profile(missing, inbox, "hermes-engineer")
    assert not (missing / "state.db").exists()
