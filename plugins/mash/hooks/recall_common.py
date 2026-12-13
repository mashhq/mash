"""Shared executable, project lookup, host payload and reply shapes, and bounded
local hook-state utilities."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Any


def resolve_binary() -> str | None:
    """`$MASH_BIN` when set, else `mash` on PATH or in `~/.local/bin`.

    Another build, such as a `mash-dev` development wrapper, runs only when
    `MASH_BIN` names it: one found on PATH may be an old build that cannot
    read the configuration, and hooks fail without a word. `mash doctor`
    names a `MASH_BIN` that is not the installed build.
    """
    explicit = os.environ.get("MASH_BIN", "").strip()
    if explicit:
        return explicit if os.access(explicit, os.X_OK) else None
    local_bin = str(Path.home() / ".local" / "bin")
    return shutil.which("mash") or shutil.which("mash", path=local_bin)


# Names the agent a payload came from, when it is not Claude Code or Codex:
# Copilot CLI's, Antigravity's and Cursor's own hook events are marked in
# `from_host`, and Mash's OpenCode plugin (`plugins/mash/opencode/index.js`)
# sends the field itself.
HOST = "mash_host"
COPILOT = "copilot"
OPENCODE = "opencode"
ANTIGRAVITY = "antigravity"
CURSOR = "cursor"
# Cursor's documentation does not name the field of the Read tool's input
# that holds the file, so the likely ones are tried in this order.
CURSOR_FILE_FIELDS = ("file_path", "path", "target_file")


def from_antigravity(payload: dict[str, Any]) -> dict[str, Any]:
    """An Antigravity hook payload in the shape these hooks read.

    These are the fields the Antigravity CLI (agy 1.5.19) sent in sessions
    run against a scripted model and against Gemini: `conversationId`,
    `workspacePaths` (the first is taken as the project) and, for
    `PreInvocation`, `lastUserInput` with `invocationNum`. That event fires
    before every model call, so the prompt is passed on only for a turn's
    first call (`invocationNum == 0`); later calls only deliver what a
    `PostToolUse` hook left for them (see `leave`).
    `PostToolUse` carries `toolCall` with the tool's `name` and `args`; the
    CLI reads a file with `read_file` and names it `Path`. The IDE's
    `view_file` and `AbsolutePath` are from Google's documentation and have
    not been seen. A missing or differently typed field is left out, and the
    hooks then say nothing.
    """
    shaped = {**payload, HOST: ANTIGRAVITY}
    conversation = payload.get("conversationId")
    if isinstance(conversation, str):
        shaped["session_id"] = conversation
    paths = payload.get("workspacePaths")
    first = paths[0] if isinstance(paths, list) and paths else None
    if isinstance(first, str) and first:
        shaped["cwd"] = (
            first[len("file://") :] if first.startswith("file://") else first
        )
    number, prompt = payload.get("invocationNum"), payload.get("lastUserInput")
    if type(number) is int and number == 0 and isinstance(prompt, str):
        shaped["prompt"] = prompt
    call = payload.get("toolCall")
    if isinstance(call, dict) and call.get("name") in ("read_file", "view_file"):
        arguments = call.get("args")
        arguments = arguments if isinstance(arguments, dict) else {}
        file = arguments.get("Path") or arguments.get("AbsolutePath")
        shaped["tool_name"] = "Read"
        shaped["tool_input"] = {"file_path": file if isinstance(file, str) else None}
    return shaped


def from_cursor(payload: dict[str, Any]) -> dict[str, Any]:
    """A Cursor hook payload in the shape these hooks read.

    As Cursor's CLI sends it (checked against cursor-agent 2026.11.22; the
    editor is not checked): every event carries `cursor_version`,
    `conversation_id` and `workspace_roots` (the first is taken as the
    project, because a plugin's hooks run in the plugin's own folder), and
    `postToolUse` carries `tool_name` and `tool_input`. The conversation is
    the session on every event, so one file read is recalled once. A missing
    or differently typed field is left out, and the hooks then say nothing.
    """
    shaped = {**payload, HOST: CURSOR}
    conversation = payload.get("conversation_id")
    if isinstance(conversation, str) and conversation:
        shaped["session_id"] = conversation
    roots = payload.get("workspace_roots")
    first = roots[0] if isinstance(roots, list) and roots else None
    if isinstance(first, str) and first:
        shaped["cwd"] = first
    arguments = payload.get("tool_input")
    if isinstance(arguments, dict):
        for field in CURSOR_FILE_FIELDS:
            if isinstance(arguments.get(field), str):
                shaped["tool_input"] = {**arguments, "file_path": arguments[field]}
                break
    return shaped


def from_host(payload: Any) -> Any:
    """A hook payload in the shape these hooks read, whichever agent sent it.

    Claude Code and Codex send snake_case fields and Claude's tool names.
    Copilot CLI's own events (`sessionStart`, `userPromptSubmitted`,
    `postToolUse`) send camelCase fields, call the tool that reads a file
    `view`, and name the file `path`. Antigravity's events name the
    conversation `conversationId` (see `from_antigravity`), and Cursor's carry
    `cursor_version` (see `from_cursor`). Anything else is
    returned unchanged: Mash's OpenCode plugin already sends the snake_case
    shape, with `HOST` set so that saving is offered only by a binary that can
    cite its sessions.
    """
    if not isinstance(payload, dict):
        return payload
    if "cursor_version" in payload:
        return from_cursor(payload)
    if "sessionId" not in payload:
        if "conversationId" in payload and "session_id" not in payload:
            return from_antigravity(payload)
        return payload
    arguments = payload.get("toolArgs")
    arguments = arguments if isinstance(arguments, dict) else {}
    tool = payload.get("toolName")
    return {
        **payload,
        "session_id": payload["sessionId"],
        "tool_name": "Read" if tool == "view" else tool,
        "tool_input": {**arguments, "file_path": arguments.get("path")},
        HOST: COPILOT,
    }


def reply(event: str, text: str, payload: Any) -> str:
    """The hook output that adds `text` to the agent's context.

    Copilot CLI reads `additionalContext` at the top level of its own events'
    output and drops Claude's `hookSpecificOutput` wrapper for session start and
    prompts, so each host gets the shape it honours. Antigravity's way to add
    context is a system message among `injectSteps`, which it takes from
    `SessionStart` and `PreInvocation` only, and Cursor's is
    `additional_context`; both reached the model in live CLI sessions.
    """
    host = payload.get(HOST) if isinstance(payload, dict) else None
    if host == COPILOT:
        return json.dumps({"additionalContext": text})
    if host == ANTIGRAVITY:
        return json.dumps({"injectSteps": [{"systemMessage": {"systemMessage": text}}]})
    if host == CURSOR:
        return json.dumps({"additional_context": text})
    output = {"hookEventName": event, "additionalContext": text}
    return json.dumps({"hookSpecificOutput": output})


def silence(payload: Any) -> str:
    """What a hook with nothing to add prints: nothing, except for Antigravity,
    whose documentation says a hook's output must be JSON, and for Cursor,
    whose documentation says a hook that exits 0 has its JSON output used;
    its CLI takes an empty object as nothing to add."""
    quiet = isinstance(payload, dict) and payload.get(HOST) in (ANTIGRAVITY, CURSOR)
    return "{}" if quiet else ""


def hands_over(payload: Any) -> bool:
    """Whether this host's file-read event cannot add context itself."""
    return isinstance(payload, dict) and payload.get(HOST) == ANTIGRAVITY


def _left(payload: Any) -> Path | None:
    session = payload.get("session_id") if isinstance(payload, dict) else None
    if not isinstance(session, str) or not session:
        return None
    name = hashlib.sha256(session.encode()).hexdigest()[:24]
    return state_dir() / "pending" / f"{name}.txt"


def leave(payload: Any, text: str) -> None:
    """Keep `text` for the session's next model call.

    Antigravity rejects any output but `{}` from `PostToolUse` (its log says
    `unknown field "injectSteps"`), and runs `PreInvocation` before the model
    call that follows the tool, so a file read's note is left here for
    `collect` to hand over. Notes left a day ago were never collected.
    """
    path = _left(payload)
    if path is None:
        return
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    cutoff = time.time() - 24 * 3600
    for old in path.parent.glob("*.txt"):
        try:
            if old.stat().st_mtime < cutoff:
                old.unlink(missing_ok=True)
        except OSError:
            pass  # Another hook removed it.
    with path.open("a", encoding="utf-8") as file:
        file.write(text + "\n")


def collect(payload: Any) -> str:
    """What `leave` kept for this session, removed as it is read."""
    path = _left(payload)
    if path is None:
        return ""
    try:
        text = path.read_text(encoding="utf-8")
        path.unlink(missing_ok=True)
    except OSError:
        return ""
    return text.strip()


class MashError(Exception):
    def __init__(self, message: str, code: int) -> None:
        super().__init__(message)
        self.code = code


def run(
    command: list[str], timeout: float, client: str | None = None
) -> subprocess.CompletedProcess[bytes]:
    if timeout <= 0:
        raise TimeoutError("deadline exceeded")
    # A hook names itself, so Mash's usage logs tell its reads from a person's.
    env = None if client is None else {**os.environ, "MASH_CLIENT": client}
    return subprocess.run(
        command,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=timeout,
        env=env,
    )


def run_mash(
    binary: str, arguments: list[str], timeout: float, client: str | None = None
) -> dict[str, Any]:
    """Mash's JSON output; raises on failure, timeout or a non-object result.

    `client` names the hook running Mash, such as `mash-file-hook`."""
    result = run([binary, *arguments], timeout, client)
    try:
        value = json.loads(result.stdout or b"null")
    except ValueError:
        value = None
    if result.returncode == 0 and isinstance(value, dict):
        return value
    error = value.get("error") if isinstance(value, dict) else None
    detail = error.get("message") if isinstance(error, dict) else None
    raise MashError(detail or "mash failed", result.returncode)


def git(directory: str, arguments: list[str], timeout: float) -> str | None:
    result = run(["git", "-C", directory, *arguments], timeout)
    text = result.stdout.decode(errors="replace").strip()
    return text if result.returncode == 0 and text else None


def resolve_project(cwd: str, timeout: float) -> tuple[str, str | None]:
    """Git toplevel and origin URL of `cwd`; a non-Git directory is its own."""
    if not Path(cwd).is_absolute() or not Path(cwd).is_dir():
        raise ValueError(f"not a directory: {cwd}")
    toplevel = git(cwd, ["rev-parse", "--show-toplevel"], timeout / 2) or cwd
    origin = git(toplevel, ["config", "--get", "remote.origin.url"], timeout / 2)
    return toplevel, origin


def saving(
    binary: str,
    session: Any,
    toplevel: str,
    repository: str | None,
    host: Any = None,
) -> str | None:
    """How an agent saves memory about its own session: the project's record
    scope and a citation by session ID, which needs no index. None when record
    capture is off, the session ID is not a plain token, or the installed
    binary predates session citations, or citations of this host's sessions
    (a plugin can be newer than its binary). `host` is the payload's `HOST`."""
    if os.environ.get("MASH_RECORD_CAPTURE", "").strip().lower() in (
        "0",
        "off",
        "false",
    ):
        return None
    if (
        not isinstance(session, str)
        or not 0 < len(session) <= 128
        or not all(c.isascii() and (c.isalnum() or c in "-_") for c in session)
    ):
        return None
    try:
        info = run_mash(binary, ["--version-info"], 1.0)
    except (OSError, subprocess.SubprocessError, TimeoutError):
        return None
    except MashError:
        # Releases before --version-info printed this from --version.
        try:
            info = run_mash(binary, ["--version"], 1.0)
        except (MashError, OSError, subprocess.SubprocessError, TimeoutError):
            return None
    citations = info.get("record_citations")
    if not isinstance(citations, list) or "session_id" not in citations:
        return None
    # Claude Code and Codex sessions could be cited before the binary listed
    # which hosts it reads; any other host must be named.
    hosts = info.get("session_citations")
    if host is not None and (not isinstance(hosts, list) or host not in hosts):
        return None
    scope = (
        {"kind": "repository", "identity": repository}
        if repository
        else {"kind": "local_project", "path": toplevel}
    )
    citation = {"session_id": session, "quote": "THEIR EXACT WORDS"}
    return (
        "use the Mash MCP record tool with scope "
        + json.dumps(scope, separators=(",", ":"))
        + " and evidence "
        + json.dumps([{**citation, "purpose": "endorsement"}], separators=(",", ":"))
        + ". The quote is checked against this session's transcript, so no"
        " indexing is needed. Mark purpose endorsement only for the person's own"
        " words; save an uncertain interpretation with review candidate. A lasting"
        " choice you make yourself with a rationale, such as how to structure the"
        " code, is a decision with details.decided_by agent: cite your own message"
        " making it with purpose report and review established"
    )


def path_key(path: str) -> str:
    """A path for comparison: forward slashes, no trailing slash, and for
    Windows drive paths (case-insensitive there) lowercase. Git reports
    "C:/Users/x" where transcripts may record "C:\\Users\\x"."""
    key = path.replace("\\", "/").rstrip("/")
    return key.lower() if len(key) > 1 and key[1] == ":" else key


def state_dir() -> Path:
    """`~/.mash/recall`, inside Mash's own directory on every platform."""
    if explicit := os.environ.get("MASH_RECALL_STATE_DIR", "").strip():
        return Path(explicit)
    return Path.home() / ".mash" / "recall"


def read_state(path: Path) -> dict[str, Any]:
    """A versioned state file, or {} when missing or unreadable."""
    try:
        value = json.loads(path.read_bytes())
    except (OSError, ValueError):
        return {}
    return value if isinstance(value, dict) and value.get("version") == 1 else {}


def write_state(path: Path, value: dict[str, Any]) -> None:
    """Atomically replace hook state; concurrent writers may lose an update.

    State only throttles indexing and repeated hints, so a lost update can cause
    redundant work but cannot alter canonical history.
    """
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    body = json.dumps({**value, "version": 1}, sort_keys=True).encode()
    descriptor, temporary = tempfile.mkstemp(prefix=".state-", dir=path.parent)
    with os.fdopen(descriptor, "wb") as output:
        output.write(body)
    os.replace(temporary, path)
