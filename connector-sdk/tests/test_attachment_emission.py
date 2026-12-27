"""Attachment-source emission in the Claude and Codex connectors.

The connectors used to validate a media block's source and discard it;
these tests pin the materialised behaviour: a retained source becomes
an SDK attachment on the message — embedded when the source carries
the bytes, a metadata-only external reference otherwise.
"""

from __future__ import annotations

import base64
import json

from mash.connector import Attachment
from mash.connectors import claude_content, codex_content
from mash.connectors.claude_records import _claude_message, _decode_record
from mash.connectors.codex_extract import _CompletedItem
from mash.connectors.codex_store_normalize import _normalize_item

_PNG = b"\x89PNG\r\n\x1a\n" + bytes(range(32))
_PNG_B64 = base64.b64encode(_PNG).decode()
_PNG_DATA_URL = f"data:image/png;base64,{_PNG_B64}"


def _claude_attachments(content: object) -> list[Attachment]:
    decoded = claude_content._decode_content(content)
    return claude_content._content_attachments(decoded)


def _codex_attachments(content: object) -> list[Attachment]:
    decoded = codex_content._decode_content(content)
    return codex_content._content_attachments(decoded)


def test_claude_base64_image_block_is_embedded() -> None:
    attachments = _claude_attachments(
        [
            {"type": "text", "text": "look"},
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": _PNG_B64,
                },
            },
        ]
    )
    assert len(attachments) == 1
    attachment = attachments[0]
    assert attachment.kind == "base64"
    assert attachment.media_type == "image/png"
    assert base64.b64decode(attachment.data or "") == _PNG


def test_claude_oversize_base64_falls_back_to_external() -> None:
    big = base64.b64encode(b"x" * (4 * 1024 * 1024 + 1)).decode()
    attachments = _claude_attachments(
        [
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": big,
                },
            }
        ]
    )
    assert len(attachments) == 1
    assert attachments[0].kind == "external"
    assert attachments[0].media_type == "image/png"
    assert attachments[0].data is None


def test_claude_invalid_base64_falls_back_to_external() -> None:
    attachments = _claude_attachments(
        [
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": "not base64!",
                },
            }
        ]
    )
    assert [a.kind for a in attachments] == ["external"]


def test_claude_url_source_and_image_url_are_external() -> None:
    attachments = _claude_attachments(
        [
            {
                "type": "image",
                "source": {"type": "url", "url": "https://example.com/a.png"},
            },
            {"type": "input_image", "image_url": "https://example.com/b.png"},
        ]
    )
    assert [a.kind for a in attachments] == ["external", "external"]


def test_claude_data_url_image_url_is_embedded() -> None:
    attachments = _claude_attachments(
        [{"type": "input_image", "image_url": _PNG_DATA_URL}]
    )
    assert len(attachments) == 1
    assert attachments[0].kind == "base64"
    assert base64.b64decode(attachments[0].data or "") == _PNG


def test_claude_tool_result_image_is_collected() -> None:
    attachments = _claude_attachments(
        [
            {
                "type": "tool_result",
                "tool_use_id": "call-1",
                "content": [
                    {
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": "image/png",
                            "data": _PNG_B64,
                        },
                    }
                ],
            }
        ]
    )
    assert len(attachments) == 1
    assert attachments[0].kind == "base64"


def test_claude_document_block_uses_document_name() -> None:
    attachments = _claude_attachments(
        [
            {
                "type": "document",
                "source": {
                    "type": "base64",
                    "media_type": "application/pdf",
                    "data": _PNG_B64,
                },
            }
        ]
    )
    assert len(attachments) == 1
    assert attachments[0].name == "document"
    assert attachments[0].media_type == "application/pdf"


def test_claude_attachments_are_capped_at_32() -> None:
    block = {
        "type": "image",
        "source": {"type": "url", "url": "https://example.com/a.png"},
    }
    attachments = _claude_attachments([block] * 40)
    assert len(attachments) == 32


def test_claude_message_threads_attachments() -> None:
    line = json.dumps(
        {
            "type": "user",
            "uuid": "11111111-1111-1111-1111-111111111111",
            "timestamp": "2026-12-27T05:00:00.000Z",
            "sessionId": "22222222-2222-2222-2222-222222222222",
            "message": {
                "role": "user",
                "content": [
                    {"type": "text", "text": "see this"},
                    {
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": "image/png",
                            "data": _PNG_B64,
                        },
                    },
                ],
            },
        }
    )
    extracted = _claude_message(_decode_record(line))
    assert extracted is not None
    assert len(extracted.attachments) == 1
    assert extracted.attachments[0].kind == "base64"


def test_codex_base64_block_is_embedded() -> None:
    attachments = _codex_attachments(
        [
            {
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": _PNG_B64,
                },
            }
        ]
    )
    assert len(attachments) == 1
    assert attachments[0].kind == "base64"
    assert base64.b64decode(attachments[0].data or "") == _PNG


def test_codex_completed_item_retains_image_references() -> None:
    item = _CompletedItem(
        {
            "type": "UserMessage",
            "id": "item-1",
            "content": [
                {"type": "text", "text": "hi"},
                {"type": "image", "image_url": _PNG_DATA_URL},
                {"type": "local_image", "path": "/tmp/shots/screen.png"},
            ],
        }
    )
    assert item.attachments == 2
    assert [a.kind for a in item.attachment_refs] == ["base64", "external"]
    assert item.attachment_refs[1].name == "screen.png"
    assert item.attachment_refs[1].media_type == "image/png"


def test_codex_store_user_message_materialises_inputs() -> None:
    text = _normalize_item(
        {
            "id": "item-2",
            "type": "userMessage",
            "content": [
                {"type": "text", "text": "hi"},
                {"type": "image", "url": _PNG_DATA_URL},
                {"type": "localImage", "path": "C:\\shots\\screen.jpg"},
            ],
        }
    )
    assert text is not None
    assert text.attachments == 2
    assert [a.kind for a in text.attachment_refs] == ["base64", "external"]
    assert text.attachment_refs[1].name == "screen.jpg"
    assert text.attachment_refs[1].media_type == "image/jpeg"


def test_codex_store_image_view_is_an_external_reference() -> None:
    text = _normalize_item(
        {"id": "item-3", "type": "imageView", "path": "/tmp/shots/view.webp"}
    )
    assert text is not None
    assert text.attachments == 1
    assert len(text.attachment_refs) == 1
    assert text.attachment_refs[0].kind == "external"
    assert text.attachment_refs[0].name == "view.webp"
    assert text.attachment_refs[0].media_type == "image/webp"
