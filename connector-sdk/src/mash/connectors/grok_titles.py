"""Grok titles layer split from grok_agent for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from mash.connector import (
    Message,
    ToolCall,
    ToolResult,
)
from mash.connectors import dialogue


def _first_user_title(items: list[Message | ToolCall | ToolResult]) -> str | None:
    for item in items:
        if isinstance(item, Message) and item.role == "user":
            title = dialogue.title(item.dialogue_text or "")
            if title is not None:
                return title
    return None
