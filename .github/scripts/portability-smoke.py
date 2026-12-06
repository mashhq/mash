"""Carry an index from one operating system to another through export/import.

    python .github/scripts/portability-smoke.py export path/to/mash DIRECTORY
    python .github/scripts/portability-smoke.py import path/to/mash DIRECTORY

`export` (run on Windows in CI) indexes a small Claude Code and OpenCode
history recorded in a Windows working directory, with CRLF line endings and
non-ASCII text, then exports it to DIRECTORY/export along with what a reader
should find. `import` (run on Linux) imports that export into a new service group,
rebuilds its search views and checks search, the exact project filter,
`list-chats` and `view` against those expectations. Standard library only.
"""

from __future__ import annotations

import json
import sqlite3
import sys
from pathlib import Path

from smoke_service import Service
from smoke_service import command as mash
from smoke_service import running

PROJECT = "C:\\work\\portable café"
MARKERS = {
    "claude-code": "portableclaude",
    "opencode": "portableopencode",
}
TEXT = "café ✓ naïve"

# Lexical search needs no models, as `mash init` configures it without them.
VIEWS = '[views.query]\nintent = "exact-mention"\n'

# Required columns from upstream OpenCode core/session/sql.ts.
OPENCODE = """
PRAGMA journal_mode=WAL;
CREATE TABLE project(id TEXT PRIMARY KEY,worktree TEXT,vcs TEXT);
CREATE TABLE session(id TEXT PRIMARY KEY,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
CREATE TABLE message(id TEXT PRIMARY KEY,session_id TEXT,time_created INTEGER,data TEXT);
CREATE TABLE part(id TEXT PRIMARY KEY,message_id TEXT,session_id TEXT,data TEXT);
CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
"""


def histories(root: Path) -> str:
    """Write the fixture histories and return their configuration."""
    claude = root / "claude" / "projects" / "portable"
    claude.mkdir(parents=True)
    record = {
        "type": "user",
        "sessionId": "portable-claude",
        "uuid": "c1",
        "cwd": PROJECT,
        "timestamp": "2026-10-28T09:00:00Z",
        "message": {"role": "user", "content": f"{MARKERS['claude-code']} {TEXT}"},
    }
    # Windows tools may end lines with CRLF.
    with open(
        claude / "portable-claude.jsonl", "w", encoding="utf-8", newline=""
    ) as file:
        file.write(json.dumps(record, ensure_ascii=False) + "\r\n")
    database = root / "opencode" / "opencode.db"
    database.parent.mkdir()
    connection = sqlite3.connect(database)
    connection.executescript(OPENCODE)
    connection.execute("INSERT INTO project VALUES('project',?,'git')", (PROJECT,))
    connection.execute(
        "INSERT INTO session VALUES('portable-opencode','project','Portable',?,1790726400000,1790726400000)",
        (PROJECT,),
    )
    connection.execute(
        "INSERT INTO session_message VALUES('o1','portable-opencode','user',1,1790726400000,?)",
        (json.dumps({"text": f"{MARKERS['opencode']} {TEXT}"}, ensure_ascii=False),),
    )
    connection.commit()
    connection.close()
    return (
        "version = 1\n"
        f"[providers.claude-code]\nroots = [{json.dumps(str(claude.parent))}]\n"
        f"[providers.opencode]\nroots = [{json.dumps(str(database))}]\n" + VIEWS
    )


def export(binary: Path, directory: Path, service: Service) -> None:
    root = directory / "source"
    root.mkdir(parents=True)
    (root / "config.toml").write_text(
        histories(root) + service.client_configuration(), encoding="utf-8"
    )
    mash(binary, root, "index")
    expected = {}
    for provider, marker in MARKERS.items():
        reply = mash(binary, root, "search", marker, "--local", "--unit", "messages")
        [hit] = reply["results"]
        expected[provider] = {
            "chat_id": hit["chat_id"],
            "project": hit["metadata"]["project"],
        }
        assert hit["metadata"]["project"] == PROJECT, hit["metadata"]
    mash(binary, root, "export", str(directory / "export"))
    (directory / "expected.json").write_text(
        json.dumps(expected, ensure_ascii=False), encoding="utf-8"
    )
    print(f"exported {len(expected)} chats recorded in {PROJECT!r}")


def import_(binary: Path, directory: Path, service: Service) -> None:
    expected = json.loads((directory / "expected.json").read_text(encoding="utf-8"))
    root = directory / "reader"
    root.mkdir()
    (root / "config.toml").write_text(
        "version = 1\nproviders = {}\n" + VIEWS + service.client_configuration(),
        encoding="utf-8",
    )
    mash(
        binary,
        root,
        "import",
        str(directory / "export"),
    )
    for provider, marker in MARKERS.items():
        want = expected[provider]
        reply = mash(binary, root, "search", marker, "--local", "--unit", "messages")
        [hit] = reply["results"]
        assert hit["chat_id"] == want["chat_id"], (hit["chat_id"], want)
        assert hit["metadata"]["project"] == PROJECT, hit["metadata"]
        # The exact project filter matches the Windows spelling here too.
        filtered = mash(
            binary,
            root,
            "search",
            marker,
            "--local",
            "--unit",
            "messages",
            "--project",
            PROJECT,
        )
        assert [result["chat_id"] for result in filtered["results"]] == [
            want["chat_id"]
        ], filtered
        message = mash(binary, root, "view", hit["lookup"]["view"]["id"])
        assert TEXT in json.dumps(message, ensure_ascii=False), message
    chats = mash(binary, root, "list-chats")
    listed = {chat["chat_id"] for chat in chats["chats"]}
    assert {want["chat_id"] for want in expected.values()} <= listed, listed
    print(f"imported and found {len(expected)} chats from {PROJECT!r}")


def main() -> int:
    mode, binary, directory = (
        sys.argv[1],
        Path(sys.argv[2]).resolve(),
        Path(sys.argv[3]).resolve(),
    )
    with running(binary, directory / f"{mode}-service") as service:
        if mode == "export":
            export(binary, directory, service)
        elif mode == "import":
            import_(binary, directory, service)
        else:
            raise SystemExit(f"unknown mode {mode!r}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
