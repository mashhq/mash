"""The schema-14 SQLite and gateway-index boundaries from Hermes v2026.6.5."""

import sqlite3
from collections.abc import Generator, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, ValidationError

MAX_SESSIONS = 10_000
MAX_MESSAGES = 100_000
MAX_CHAT_BYTES = 200 * 1024 * 1024
Seconds = Annotated[float, Field(ge=0, allow_inf_nan=False)]


class SourceError(ValueError):
    """An unsupported or incomplete source whose last indexed history is retained."""


class SourceModel(BaseModel):
    model_config = ConfigDict(strict=True, extra="ignore")


class Session(SourceModel):
    id: str
    source: str
    title: str | None
    system_prompt: str | None
    cwd: str | None
    parent_session_id: str | None
    started_at: Seconds
    ended_at: Seconds | None
    end_reason: str | None


class Row(SourceModel):
    id: int
    role: Literal["user", "assistant", "system", "developer", "tool", "session_meta"]
    content: str | None
    tool_calls: str | None
    tool_call_id: str | None
    timestamp: Seconds
    platform_message_id: str | None
    observed: Literal[0]


class Origin(SourceModel):
    platform: str
    chat_id: str
    chat_type: Literal["dm", "group", "channel", "thread"]
    thread_id: str | None = None
    parent_chat_id: str | None = None
    guild_id: str | None = None


class GatewayEntry(SourceModel):
    session_id: str
    origin: Origin | None = None


INDEX = TypeAdapter(dict[str, GatewayEntry])


def origins(profile: Path) -> dict[str, Origin]:
    path = profile / "sessions" / "sessions.json"
    if not path.exists():
        return {}
    with path.open("rb") as stream:
        data = stream.read(16 * 1024 * 1024 + 1)
    if len(data) > 16 * 1024 * 1024:
        raise SourceError("gateway index exceeds 16 MiB")
    try:
        entries = INDEX.validate_json(data)
    except ValidationError as error:
        raise SourceError("unsupported gateway index") from error
    result: dict[str, Origin] = {}
    for entry in entries.values():
        if entry.origin is None:
            continue
        previous = result.get(entry.session_id)
        if previous is not None and previous != entry.origin:
            raise SourceError("gateway index has conflicting origins for one session")
        result[entry.session_id] = entry.origin
    return result


@contextmanager
def snapshot(profile: Path) -> Generator[sqlite3.Connection]:
    # mode=ro includes live WAL changes and refuses to create a missing source.
    # immutable=1 would silently miss the running gateway's WAL.
    db = sqlite3.connect(
        (profile.resolve() / "state.db").as_uri() + "?mode=ro", uri=True
    )
    db.row_factory = sqlite3.Row
    try:
        db.execute("PRAGMA query_only=ON")
        db.execute("BEGIN")
        version = db.execute("SELECT version FROM schema_version").fetchall()
        if len(version) != 1 or version[0][0] != 14:
            raise SourceError("this connector requires Hermes history schema 14")
        yield db
    finally:
        db.rollback()
        db.close()


def sessions(db: sqlite3.Connection) -> list[Session]:
    rows = db.execute(
        "SELECT id,source,title,system_prompt,cwd,parent_session_id,started_at,"
        "ended_at,end_reason FROM sessions ORDER BY started_at,id LIMIT ?",
        (MAX_SESSIONS + 1,),
    ).fetchall()
    if len(rows) > MAX_SESSIONS:
        raise SourceError("profile exceeds 10,000 sessions")
    try:
        return [Session.model_validate(dict(row)) for row in rows]
    except ValidationError as error:
        raise SourceError("unsupported session metadata") from error


def messages(db: sqlite3.Connection, session_id: str) -> Iterator[Row]:
    rows = db.execute(
        "SELECT id,role,content,tool_calls,tool_call_id,timestamp,"
        "platform_message_id,observed "
        "FROM messages WHERE session_id=? AND active=1 ORDER BY id LIMIT ?",
        (session_id, MAX_MESSAGES + 1),
    )
    total = 0
    for count, raw in enumerate(rows, start=1):
        if count > MAX_MESSAGES:
            raise SourceError("session exceeds 100,000 active rows")
        try:
            row = Row.model_validate(dict(raw))
        except ValidationError as error:
            raise SourceError(
                "unsupported message row or observed-only context"
            ) from error
        total += len((row.content or "").encode()) + len(
            (row.tool_calls or "").encode()
        )
        if total > MAX_CHAT_BYTES:
            raise SourceError("session exceeds 200 MiB of source content")
        yield row
