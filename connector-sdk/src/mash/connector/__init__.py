"""Stream custom agent histories to Mash over a local pipe.

The SDK uses Pydantic and installs independently of Mash Insights.
"""

from .attachments import Attachment
from .connector import ReadDiagnostics, Source, serve
from .foundation import (
    ChatInventory,
    Discovery,
    FileStamp,
    SourceProblem,
    connector_source_key,
    inventory_chat,
    isolate_stores,
    source_identity_key,
    stable_id,
    stamp_file,
    walk_roots,
)
from .models import (
    Chat,
    ChatStart,
    Execution,
    InvalidChat,
    Message,
    SubagentInfo,
    ToolCall,
    ToolCallActivity,
    ToolResult,
    ToolResultActivity,
    derive_id,
)
from .provenance import ChatOrigin, Participant

__all__ = [
    "Attachment",
    "Chat",
    "ChatInventory",
    "ChatOrigin",
    "ChatStart",
    "Discovery",
    "Execution",
    "FileStamp",
    "InvalidChat",
    "Message",
    "Participant",
    "ReadDiagnostics",
    "Source",
    "SourceProblem",
    "SubagentInfo",
    "ToolCall",
    "ToolCallActivity",
    "ToolResult",
    "ToolResultActivity",
    "connector_source_key",
    "derive_id",
    "inventory_chat",
    "isolate_stores",
    "serve",
    "source_identity_key",
    "stable_id",
    "stamp_file",
    "walk_roots",
]
