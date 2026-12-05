import pytest

from mash.insights import Dataset
from mash.insights.models import (
    Chat,
    Column,
    Evidence,
    Memory,
    Message,
    Provenance,
    Source,
    Turn,
)
from mash.insights.result import QueryResult


@pytest.fixture
def dataset():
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
    return Dataset(
        source_revision="fixture-v1",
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


@pytest.fixture
def result_fixture(dataset):
    def build(columns, rows, *, sql="SELECT fixture", parameters=None):
        return QueryResult(
            columns=[Column(name=name, type=kind) for name, kind in columns],
            rows=rows,
            truncated=False,
            provenance=Provenance(
                source_revision="fixture-v1",
                sources=dataset.sources,
                sql=sql,
                parameters=parameters or {},
                executed_at="2025-01-01T00:00:00+00:00",
            ),
        )

    return build


@pytest.fixture
def analysis_session():
    """Exercise SDK numerical methods against an in-process service test double."""
    import time
    from contextlib import contextmanager
    from unittest.mock import patch

    from mash.insights import connect
    from mash.insights.analysis import runtime
    from mash.insights.analysis.models import AnalysisRequest, PreparedAnalysis
    from mash.insights.service import AnalysisQuery

    @contextmanager
    def open_session(dataset, **configuration):
        def respond(payload, response, **bounds):
            assert isinstance(payload, AnalysisQuery)
            options = payload.request
            deadline = time.monotonic() + options.limits.timeout_ms / 1000
            request = AnalysisRequest(
                operation="analysis", dataset=dataset, request=options
            )
            if options.needs_embeddings():
                prepared = runtime.run(
                    request.model_copy(
                        update={
                            "request": options.model_copy(
                                update={"action": "prepare", "timeline": None}
                            )
                        }
                    ),
                    deadline=deadline,
                    cancel_event=bounds.get("cancel_event"),
                )
                assert isinstance(prepared, PreparedAnalysis)
                request.embedding_batch = runtime.embed(
                    prepared,
                    executable="mash",
                    config=None,
                    device=options.embeddings.device,
                    deadline=deadline,
                    cancel_event=bounds.get("cancel_event"),
                )
            return runtime.run(
                request, deadline=deadline, cancel_event=bounds.get("cancel_event")
            )

        with patch("mash.insights.source.request", side_effect=respond):
            with connect(**configuration) as session:
                yield session

    return open_session
