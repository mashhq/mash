"""Remove complete standalone runtime notices while preserving quoted examples."""

import re

OPEN = "<side-sessions-event>"
CLOSE = "</side-sessions-event>"
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
START = re.compile(r"^ {0,3}<side-sessions-event>")
END = re.compile(r"</side-sessions-event>[ \t]*(?:\r?\n)?$")
# Claude Code records an interrupted request as a user message of its own.
INTERRUPTED = re.compile(
    r"^ {0,3}\[Request interrupted by user(?: for tool use)?\][ \t]*(\r?\n)?$"
)


def remove_runtime_notices(content: str) -> tuple[str, int]:
    """Recognize exact tags outside Markdown code fences and quoted/indented lines.

    A whole line reading "[Request interrupted by user]" (or "... for tool use")
    is a notice too. Nested, incomplete and inline tags are preserved. A removed
    block leaves its final newline so adjacent dialogue retains its original
    line boundaries.
    """
    kept: list[str] = []
    pending: list[str] = []
    fence = ""
    invalid = False
    depth = 0
    removed = 0
    for line in content.splitlines(keepends=True):
        marker = FENCE.match(line)
        if marker and pending:
            kept.extend(pending)
            pending = []
        if fence:
            kept.append(line)
            if (
                marker
                and marker[1][0] == fence[0]
                and len(marker[1]) >= len(fence)
                and not marker[2].strip()
            ):
                fence = ""
            continue
        if pending:
            pending.append(line)
            invalid |= OPEN in line
            depth += line.count(OPEN)
        elif marker:
            fence = marker[1]
            kept.append(line)
            continue
        elif interrupted := INTERRUPTED.match(line):
            removed += 1
            kept.append(interrupted[1] or "")
            continue
        elif START.match(line):
            pending = [line]
            invalid = line.count(OPEN) != 1
            depth = line.count(OPEN)
        else:
            kept.append(line)
            continue
        if CLOSE in line:
            depth -= line.count(CLOSE)
            if depth > 0:
                continue
            if invalid or depth != 0 or not END.search(line):
                kept.extend(pending)
            else:
                removed += 1
                kept.append(line[len(line.rstrip("\r\n")) :])
            pending = []
            invalid = False
    kept.extend(pending)
    return "".join(kept), removed
