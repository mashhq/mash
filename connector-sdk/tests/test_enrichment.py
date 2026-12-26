"""Provenance evidence capture, ported from mash-ingest's enrichment tests."""

from typing import Any, cast

import pytest

from mash.connector import JSON, Chat, Message, ToolCall, ToolResult
from mash.connectors.enrichment import EvidenceError, capture


def _chat(
    *,
    title: str | None = "Please fix the index schema today.",
    project: str | None = "repo",
    repository: str | None = None,
    started_at: int | None = 1000,
    updated_at: int | None = 3000,
    messages: list[Message | ToolCall | ToolResult] | None = None,
    title_origin: dict[str, JSON] | None = None,
    timestamp_origins: dict[str, JSON] | None = None,
) -> Chat:
    return Chat(
        id="chat",
        title=title,
        project=project,
        repository=repository,
        started_at=started_at,
        updated_at=updated_at,
        messages=(
            messages
            if messages is not None
            else [
                Message(
                    id="first",
                    role="user",
                    text="Please fix the index schema today.",
                    at=1000,
                ),
                Message(id="reply", role="assistant", text="Done.", at=2000),
                Message(id="last", role="user", text="Thanks.", at=3000),
            ]
        ),
        title_origin=title_origin,
        timestamp_origins=timestamp_origins,
    )


def _evidence(provider: str, chat: Chat) -> dict[str, Any]:
    return cast("dict[str, Any]", capture(provider, chat))


def test_base_provider_gets_unknown_origins():
    evidence = _evidence("cursor", _chat(repository="https://example.com/repo"))
    assert evidence == {
        "version": 1,
        "title": {"kind": "unknown"},
        "project": {"kind": "unknown"},
        "repository": {"kind": "unknown"},
        "timestamps": {
            "created_at": {"kind": "unknown"},
            "updated_at": {"kind": "unknown"},
        },
    }


def test_absent_metadata_has_absent_evidence():
    evidence = _evidence("cursor", _chat(title=None, project=None, started_at=None))
    assert evidence["title"] is None
    assert evidence["project"] is None
    assert evidence["repository"] is None
    assert evidence["timestamps"]["created_at"] is None
    assert evidence["timestamps"]["updated_at"] == {"kind": "unknown"}


def test_claude_code_summary_selects_boundaries_and_title():
    evidence = _evidence("claude-code", _chat())
    assert evidence["title"] == {
        "kind": "first-visible-user-message",
        "message_id": "first",
        "rule_version": 1,
    }
    assert evidence["project"] == {"kind": "source-metadata", "field": "cwd"}
    assert evidence["repository"] is None
    assert evidence["timestamps"] == {
        "created_at": {
            "kind": "message-boundary",
            "message_id": "first",
            "selection": "minimum",
            "rule_version": 1,
        },
        "updated_at": {
            "kind": "message-boundary",
            "message_id": "last",
            "selection": "maximum",
            "rule_version": 1,
        },
    }


def test_summary_ties_keep_the_smallest_message_id():
    chat = _chat(
        messages=[
            Message(id="b", role="user", text="One.", at=1000),
            Message(id="a", role="user", text="Two.", at=1000),
        ],
        title=None,
        started_at=1000,
        updated_at=1000,
    )
    evidence = _evidence("codex", chat)
    assert evidence["timestamps"]["created_at"]["message_id"] == "a"
    assert evidence["timestamps"]["updated_at"]["message_id"] == "a"


def test_summary_mismatch_keeps_unknown_origins():
    evidence = _evidence("claude-code", _chat(title="A different title"))
    assert evidence["title"] == {"kind": "unknown"}
    evidence = _evidence("claude-code", _chat(started_at=500))
    assert evidence["timestamps"]["created_at"] == {"kind": "unknown"}
    assert evidence["timestamps"]["updated_at"]["kind"] == "message-boundary"


def test_opencode_selects_session_fields():
    evidence = _evidence("opencode", _chat(repository="repo.git"))
    assert evidence["title"] == {"kind": "source-metadata", "field": "session.title"}
    assert evidence["project"] == {
        "kind": "source-metadata",
        "field": "session.directory",
    }
    assert evidence["repository"] == {
        "kind": "source-metadata",
        "field": "project.worktree",
    }
    assert evidence["timestamps"] == {
        "created_at": {
            "kind": "source-metadata",
            "field": "session.time_created",
            "rule_version": 1,
        },
        "updated_at": {
            "kind": "source-metadata",
            "field": "session.time_updated",
            "rule_version": 1,
        },
    }


def _codex_store_chat(**overrides: Any) -> Chat:
    fields: dict[str, Any] = {
        "title_origin": {"kind": "source-metadata", "field": "threads.title"},
        "timestamp_origins": {
            "created_at": {
                "kind": "source-metadata",
                "field": "threads.created_at_ms",
                "rule_version": 1,
            },
            "updated_at": {
                "kind": "source-metadata",
                "field": "threads.updated_at",
                "rule_version": 1,
            },
        },
    }
    fields.update(overrides)
    return _chat(**fields)


def test_codex_store_adapter_origins_replace_the_defaults():
    evidence = _evidence("codex", _codex_store_chat())
    assert evidence["title"] == {"kind": "source-metadata", "field": "threads.title"}
    assert evidence["timestamps"]["created_at"]["field"] == "threads.created_at_ms"
    assert evidence["timestamps"]["updated_at"]["field"] == "threads.updated_at"


def test_adapter_title_origin_without_a_title_fails():
    with pytest.raises(EvidenceError):
        capture("codex", _codex_store_chat(title=None))


def test_adapter_timestamp_selection_must_match_the_provider():
    origins = {
        "created_at": {
            "kind": "message-boundary",
            "message_id": "last",
            "selection": "maximum",
            "rule_version": 1,
        },
        "updated_at": {
            "kind": "source-metadata",
            "field": "threads.updated_at",
            "rule_version": 1,
        },
    }
    with pytest.raises(EvidenceError):
        capture("codex", _codex_store_chat(timestamp_origins=origins))
