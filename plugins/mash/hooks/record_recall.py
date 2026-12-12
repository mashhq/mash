"""Bounded, dependency-free MCP client for the hooks' local record context.

The host supplies only Python's standard library. Rust owns selection, privacy
and ranking; this client only validates and renders the returned summaries.
"""

from __future__ import annotations

import asyncio
import json
import os
import subprocess
from dataclasses import dataclass
from typing import Any

PROTOCOL = "2025-06-18"
MAX_LINE = 65536
KINDS = {"decision", "preference", "note"}
REVIEWS = {"current": "established", "candidate": "candidate"}
OFF = ("0", "off", "false")
MORE = "- More records may exist; use list_records to inspect them."


@dataclass(frozen=True)
class Hint:
    record_id: str
    revision: int
    kind: str
    statement: str
    confirmed: bool
    agent: bool = False
    # The machine that saved it, when that is not this one.
    machine: str | None = None

    @classmethod
    def parse(cls, value: Any, local: str | None = None) -> Hint:
        if (
            not isinstance(value, dict)
            or value.get("status") not in REVIEWS
            or value.get("conflicted", False) is not False
        ):
            raise ValueError("recall returned a stale, inactive or contested record")
        body = value.get("body")
        # The label shown to the agent must agree with the stored review state.
        if not isinstance(body, dict) or body.get("review") != REVIEWS[value["status"]]:
            raise ValueError("recall status disagrees with the record's review")
        details = body.get("details")
        kind = details.get("kind") if isinstance(details, dict) else None
        record_id, revision = value.get("id"), value.get("revision")
        statement = body.get("statement")
        if (
            kind not in KINDS
            or not isinstance(record_id, str)
            or not 0 < len(record_id) <= 512
            or type(revision) is not int
            or revision < 1
            or not isinstance(statement, str)
            or not 0 < len(statement) <= 4096
        ):
            raise ValueError("invalid recall item")
        # Services before group recall name no machine: the record is local.
        node, also = value.get("node_id"), value.get("also_on", [])
        if not (node is None or machine_name(node)) or not (
            isinstance(also, list) and all(machine_name(other) for other in also)
        ):
            raise ValueError("invalid recall machine")
        elsewhere = node is not None and node != local and local not in also
        # A choice the agent made itself is settled, but not the person's word.
        agent = kind == "decision" and details.get("decided_by") == "agent"
        confirmed = value["status"] == "current"
        machine = node if elsewhere else None
        return cls(record_id, revision, kind, statement, confirmed, agent, machine)

    def line(self) -> str:
        statement = " ".join(self.statement.split())
        if len(statement) > 220:
            statement = statement[:219] + "…"
        record = {"id": self.record_id}
        if self.machine:
            record["node_id"] = self.machine
        lookup = json.dumps(record, separators=(",", ":"))
        label = f"agent {self.kind}" if self.agent else self.kind
        if not self.confirmed:
            label = f"unconfirmed {label}"
        saved = f" (saved on {self.machine})" if self.machine else ""
        return f"- {label}: {statement}{saved} get_record={lookup}"


def machine_name(value: Any, limit: int = 128) -> bool:
    """A machine identity as the service names it: one bounded printable word."""
    return (
        isinstance(value, str)
        and 0 < len(value) <= limit
        and value.isprintable()
        and not any(character.isspace() for character in value)
    )


class Unavailable(Exception):
    """Recall could not answer; the reason is shown to the agent."""

    def line(self) -> str:
        reason = " ".join(str(self).split())
        if len(reason) > 160:
            reason = reason[:159] + "…"
        return f"Mash memory unavailable: {reason}; run /mash:status"


async def reply(process: asyncio.subprocess.Process, expected: int) -> dict[str, Any]:
    assert process.stdout is not None
    for _ in range(16):
        line = await process.stdout.readline()
        if not line or len(line) > MAX_LINE:
            raise ValueError("missing or oversized MCP response")
        value = json.loads(line)
        if not isinstance(value, dict) or value.get("jsonrpc") != "2.0":
            raise ValueError("invalid MCP response")
        if value.get("id") != expected:
            if "id" in value:
                raise ValueError("unexpected MCP response or request")
            continue  # Bounded notifications, within the overall deadline.
        result = value.get("result")
        if "error" in value or not isinstance(result, dict):
            raise ValueError("MCP request failed")
        return result
    raise ValueError("too many MCP notifications")


async def exchange(
    process: asyncio.subprocess.Process, name: str, arguments: dict[str, Any]
) -> dict[str, Any]:
    writer = process.stdin
    assert writer is not None

    async def send(message: dict[str, Any]) -> None:
        writer.write(json.dumps({"jsonrpc": "2.0", **message}).encode() + b"\n")
        await writer.drain()

    await send(
        {
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "mash-recall-hook", "version": "1"},
            },
        }
    )
    initialized = await reply(process, 1)
    if initialized.get("protocolVersion") != PROTOCOL:
        raise ValueError("unsupported MCP protocol")
    await send({"method": "notifications/initialized"})
    await send(
        {
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments,
            },
        }
    )
    result = await reply(process, 2)
    if result.get("isError"):
        content = result.get("content")
        first = content[0] if isinstance(content, list) and content else None
        text = first.get("text") if isinstance(first, dict) else None
        raise ValueError(
            text if isinstance(text, str) else "record hook request failed"
        )
    packet = result.get("structuredContent")
    if not isinstance(packet, dict):
        raise ValueError("missing structured hook response")
    return packet


@dataclass(frozen=True)
class Recalled:
    lines: list[str]
    # More records may exist than were returned.
    more: bool = False


async def fetch(
    binary: str, arguments: dict[str, Any], timeout: float, cwd: str | None = None
) -> Recalled:
    packet = await fetch_result(binary, "recall_records", arguments, timeout, cwd)
    if not isinstance(packet.get("records"), list):
        raise ValueError("missing recall records")
    if len(packet["records"]) > 3 or len(json.dumps(packet).encode()) > 16384:
        raise ValueError("oversized recall packet")
    local = packet.get("local_node")
    if not (local is None or machine_name(local)):
        raise ValueError("invalid recall machine")
    hints = [Hint.parse(item, local).line() for item in packet["records"]]
    more = bool(hints) and bool(packet.get("scan_limited") or packet.get("truncated"))
    return Recalled(hints, more)


async def fetch_result(
    binary: str,
    name: str,
    arguments: dict[str, Any],
    timeout: float,
    cwd: str | None = None,
) -> dict[str, Any]:
    """One tool call to a `mash mcp` started in `cwd`, the project's folder.

    Mash reads that folder's Git checkout when a recall names it, so memory
    saved under the repository's earlier address, or from another worktree
    of it, is recalled. A folder that is gone starts Mash where the hook is.
    """
    process = await asyncio.create_subprocess_exec(
        binary,
        "mcp",
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        limit=MAX_LINE,
        cwd=cwd if cwd and os.path.isdir(cwd) else None,
    )
    try:
        return await asyncio.wait_for(exchange(process, name, arguments), timeout)
    finally:
        if process.returncode is None:
            try:
                process.kill()
            except ProcessLookupError:
                pass
        await process.wait()


def hints(
    binary: str,
    project: str,
    repository: str | None,
    timeout: float,
    file: str | None = None,
) -> list[str]:
    """Fail open within a small share of the caller's remaining deadline."""
    try:
        recalled = recall(binary, project, repository, timeout, file)
    except Unavailable:
        return []
    return recalled.lines + ([MORE] if recalled.more else [])


def scope(project: str, repository: str | None) -> dict[str, str]:
    if repository:
        return {"kind": "repository", "identity": repository}
    return {"kind": "local_project", "path": project}


def recall(
    binary: str,
    project: str,
    repository: str | None,
    timeout: float,
    file: str | None = None,
) -> Recalled:
    """Record lines within a small share of the caller's remaining deadline,
    or `Unavailable` naming why there are none."""
    if os.environ.get("MASH_RECORD_RECALL", "").lower().strip() in OFF:
        return Recalled([])
    if timeout <= 0:
        return Recalled([])
    arguments: dict[str, Any] = {
        "scope": scope(project, repository),
        "limit": 3,
        "byte_budget": 4096,
    }
    if file is not None:
        arguments["file"] = file
    try:
        return asyncio.run(fetch(binary, arguments, min(timeout, 0.75), project))
    except asyncio.TimeoutError as error:
        raise Unavailable("it did not answer in time") from error
    except (OSError, ValueError, TypeError, KeyError) as error:
        raise Unavailable(str(error) or type(error).__name__) from error
