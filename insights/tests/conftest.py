import pytest

from mash_insights import Snapshot
from mash_insights.models import Chat, Evidence, Memory, Message, Source, Turn


@pytest.fixture
def snapshot():
    sources = [
        Source(
            id=name,
            node=name,
            revision=3,
            record_revision="r1",
            schema_version=68,
            coverage="complete",
        )
        for name in ("laptop", "server")
    ]
    return Snapshot(
        snapshot_id="fixture-v1",
        sources=sources,
        chats=[
            Chat(
                source_id=s.id,
                id="same-chat",
                agent=agent,
                project="mash",
                started_at=1735689600000,
            )
            for s, agent in zip(sources, ["codex", "claude-code"], strict=True)
        ],
        messages=[
            Message(
                source_id="laptop",
                id="m1",
                chat_id="same-chat",
                turn_id="t1",
                ordinal=0,
                role="user",
                content="Hello",
                created_at=1735689600000,
            )
        ],
        turns=[
            Turn(
                source_id="laptop",
                id="t1",
                chat_id="same-chat",
                boundary="start",
                closed=False,
            )
        ],
        memories=[
            Memory(
                source_id="laptop",
                id="r1",
                kind="preference",
                scope="mash",
                revision=1,
                body="Use clear names",
                recorded_at=1735689600000,
            )
        ],
        evidence=[
            Evidence(
                source_id="laptop",
                record_id="r1",
                revision=1,
                chat_id="same-chat",
                message_id="m1",
                quote="Hello",
            )
        ],
    )
