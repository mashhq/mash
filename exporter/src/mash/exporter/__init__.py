"""Stream custom agent histories to Mash over a local pipe.

The exporter uses Pydantic. It installs independently of Mash Insights.
"""

from .attachments import Attachment
from .connector import Source, serve
from .models import Chat, InvalidChat, Message, ToolCall, ToolResult, derive_id
from .provenance import ChatOrigin, Participant

__all__ = [
    "Attachment",
    "Chat",
    "ChatOrigin",
    "InvalidChat",
    "Message",
    "Participant",
    "Source",
    "ToolCall",
    "ToolResult",
    "derive_id",
    "serve",
]
