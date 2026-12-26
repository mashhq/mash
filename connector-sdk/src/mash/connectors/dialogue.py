"""Canonical interpretation of visible dialogue.

A faithful port of ``crates/mash-ingest/src/dialogue.rs``. Canonical records
retain all context; this module computes the searchable dialogue projection:
agent-injected context blocks are removed, dedicated injected messages are
suppressed wholesale, and a person's typed slash commands, question answers,
and post-mention requests are recovered in the form they were written.
"""

from __future__ import annotations

import json

CONTEXT_TAGS: tuple[str, ...] = (
    "system-reminder",
    "environment_context",
    "permissions",
    "collaboration_mode",
    "skills_instructions",
    "recommended_plugins",
    "multi_agent_role",
    "multi_agent_mode",
    "in-app-browser-context",
    "codex_internal_context",
    "realtime_delegation",
    "task-notification",
    "local-command-caveat",
    "local-command-stdout",
    "local-command-stderr",
    "artifact-view-context",
)

_WHOLE_MESSAGE_PREFIXES: tuple[str, ...] = (
    "Base directory for this skill:",
    "The following is the Codex agent history added since your last "
    "approval assessment.",
    "This session is being continued from a previous conversation that "
    "ran out of context.",
    "This conversation is a continuation of an earlier chat.",
)


def visible(role: str, text: str) -> str:
    """The searchable dialogue text for a message with the given role.

    Only ``user`` and ``assistant`` roles carry dialogue; every other role
    projects to the empty string, exactly as ``dialogue.rs::visible`` does.
    """

    if role not in ("user", "assistant"):
        return ""
    trimmed = text.lstrip()
    # Skill bodies have no reliable closing delimiter. These are dedicated
    # injected messages, not arbitrary references to skills in ordinary prose.
    if trimmed.startswith(_WHOLE_MESSAGE_PREFIXES):
        return ""
    if role == "user":
        typed = _command(trimmed)
        if typed is None:
            typed = _answers(trimmed)
        if typed is None:
            typed = _request_after_mentions(trimmed)
        if typed is not None:
            return without_context_blocks(typed, CONTEXT_TAGS)
    result = without_context_blocks(text, CONTEXT_TAGS)
    if trimmed.startswith("# AGENTS.md instructions") and "<INSTRUCTIONS>" in text:
        result = remove_blocks(result, "INSTRUCTIONS")
        end = result.find("\n")
        end = len(result) if end == -1 else end
        result = result[end:].lstrip()
    return result


def _block(text: str, name: str) -> str | None:
    """The text between ``<name>`` and ``</name>``, when the block is complete."""

    opening = f"<{name}>"
    start = text.find(opening)
    if start == -1:
        return None
    start += len(opening)
    end = text.find(f"</{name}>", start)
    if end == -1:
        return None
    return text[start:end]


def _command(text: str) -> str | None:
    """A slash command as the person typed it.

    Claude Code records ``/goal fix it`` as ``<command-name>``,
    ``<command-message>`` and ``<command-args>`` blocks.
    """

    if not (text.startswith("<command-name>") or text.startswith("<command-message>")):
        return None
    name = _block(text, "command-name")
    if name is None:
        return None
    arguments = _block(text, "command-args") or ""
    return f"{name.strip()} {arguments.strip()}".strip()


def _answers(text: str) -> str | None:
    """The answers a person gave to questions Codex asked.

    The record repeats each question and its internal identity; only the
    answers are theirs.
    """

    if not text.startswith("<send_user_message_question_reply>"):
        return None
    replies: list[object] = []
    body = _block(text, "send_user_message_question_reply")
    if body is not None:
        try:
            parsed = json.loads(body.strip())
        except ValueError:
            parsed = None
        if isinstance(parsed, list):
            replies = parsed
    answers: list[str] = []
    for reply in replies:
        # serde fails the whole vector on a malformed element, and the Rust
        # code falls back to no replies at all in that case.
        if not isinstance(reply, dict):
            return ""
        answer = reply.get("answer")
        if answer is not None and not isinstance(answer, str):
            return ""
        if isinstance(answer, str):
            answers.append(answer)
    return "\n".join(answers)


def _request_after_mentions(text: str) -> str | None:
    """The request under Codex's list of mentioned files.

    The list is paths Codex wrote; an unreadable preamble leaves nothing the
    person typed.
    """

    if not text.startswith("# Files mentioned by the user:"):
        return None
    request = ""
    heading = text.find("\n## My request")
    if heading != -1:
        after = text[heading + 1 :]
        end = after.find("\n")
        if end != -1:
            request = after[end + 1 :]
    return request.strip()


def without_context_blocks(text: str, tags: tuple[str, ...]) -> str:
    result = text
    for tag in tags:
        result = remove_blocks(result, tag)
    return result


def remove_blocks(text: str, tag: str) -> str:
    opening = f"<{tag}"
    closing = f"</{tag}>"
    cursor = 0
    copied = 0
    output: str | None = None
    while True:
        relative = text.find(opening, cursor)
        if relative == -1:
            break
        start = relative
        boundary = start + len(opening)
        # Markdown examples are user-authored evidence, not injected context.
        if text[:start].count("`") % 2 != 0:
            cursor = boundary
            continue
        # Attribute-bearing context blocks are allowed; longer tag names aren't.
        if boundary >= len(text) or text[boundary] not in ">\n\t ":
            cursor = boundary
            continue
        end: int | None = None
        closing_at = text.find(closing, boundary)
        if closing_at != -1:
            end = closing_at + len(closing)
        else:
            opening_end = text.find(">", boundary)
            if opening_end != -1:
                labeled_close = f"</{text[start + 1 : opening_end]}>"
                labeled_at = text.find(labeled_close, opening_end)
                if labeled_at != -1:
                    end = labeled_at + len(labeled_close)
        if end is None:
            line = text[:start].rsplit("\n", 1)[-1] if start else ""
            if line.strip():
                cursor = boundary
                continue
            # Incomplete serialized context is still context, not evidence.
            output = (output or "") + text[copied:start]
            cursor = len(text)
            copied = cursor
            break
        output = (output or "") + text[copied:start]
        cursor = end
        copied = end
    if output is not None:
        output += text[copied:]
        return output.strip()
    return text


def title(text: str) -> str | None:
    """A chat title from a first user message, as ``dialogue.rs::title``."""

    # Older indexes may have truncated an injected header before its delimiter.
    if text.lstrip().startswith("# AGENTS.md instructions"):
        return None
    clean = visible("user", text).strip()
    if not clean:
        return None
    return clean[:120]
