"""Semantic topic fitting keeps source membership and library semantics explicit."""

import socket
import sys
import time

import numpy as np
import pytest
from pydantic import ValidationError

from mash import insights
from mash.insights import AnalyticsError
from mash.insights.analysis.controls import AnalysisControls, SemanticFocus
from mash.insights.analysis.models import (
    AnalysisCoverage,
    AnalysisOptions,
    AnalysisRequest,
    EmbeddingBatch,
    EmbeddingVector,
    Guidance,
    PreparedAnalysis,
    PreparedUnit,
    UnitRef,
)
from mash.insights.analysis.results import TopicResult
from mash.insights.analysis.runtime import invoke
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.topic_fit import topics


@pytest.fixture
def prepared():
    texts = ["orchard apple fruit", "database query table", "piano jazz music"]
    units = [
        PreparedUnit(
            ref=UnitRef(source_id=f"node-{index % 2}", chat_id=str(index)),
            title=f"Chat {index}",
            content=texts[index // 4],
            fingerprint=f"fingerprint-{index}",
            timestamps=[1735689600000],
            project="fixture",
        )
        for index in range(12)
    ]
    return PreparedAnalysis(
        snapshot_id="fixture",
        unit="chat",
        text="user",
        sources=[],
        units=units,
        coverage=AnalysisCoverage(
            selected_units=12,
            empty_units=0,
            eligible_units=12,
            sampled_out_units=0,
            attempted_units=12,
        ),
    )


def batch(prepared):
    return EmbeddingBatch(
        recipe="fixture-embeddings",
        device="cpu",
        model="fixture",
        dimensions=3,
        vectors=[
            EmbeddingVector(
                fingerprint=unit.fingerprint,
                values=np.eye(3)[index // 4].tolist(),
            )
            for index, unit in enumerate(prepared.units)
        ],
    )


def options(**kwargs):
    return AnalysisOptions(
        action="topics",
        topic_count=3,
        seed=42,
        controls=AnalysisControls(topic_algorithm="bertopic", **kwargs),
    )


@pytest.fixture
def installed(monkeypatch):
    pytest.importorskip("bertopic")

    def reject_network(*args, **kwargs):
        raise AssertionError("Analysis attempted a network connection")

    monkeypatch.setattr(socket.socket, "connect", reject_network)
    monkeypatch.setattr(socket.socket, "connect_ex", reject_network)
    monkeypatch.setattr(socket, "create_connection", reject_network)


def test_assignments_terms_and_duplicate_text_identities(prepared, installed):
    result = topics(prepared, options(), batch(prepared))
    assert result.score_kind == "assignment"
    assert result.warnings == []
    assert [topic.matched_units for topic in result.topics] == [4, 4, 4]
    assert all(topic.weighted_units is None for topic in result.topics)
    assert result.unclassified == []
    assert result.provenance.software["bertopic"]
    assert result.provenance.embedding_recipe == "fixture-embeddings"
    assert (
        np.asarray(list(result.topic_weights.values())).sum(axis=0).tolist() == [1] * 12
    )
    all_refs = []
    for topic in result.topics:
        members = result.members(topic.id).members
        assert len(members) == 4
        assert {member.weight for member in members} == {1}
        assert all(
            ref in [member.ref for member in members]
            for ref in topic.representative_units
        )
        all_refs.extend(member.ref for member in members)
        assert 0 < sum(term.weight for term in topic.terms) <= 1.000000001
    assert sorted((ref.source_id, ref.chat_id) for ref in all_refs) == sorted(
        (unit.ref.source_id, unit.ref.chat_id) for unit in prepared.units
    )
    assert [row[2] for row in result.table().rows] == [4, 4, 4]
    chart = result.table().vega_lite
    assert chart is not None
    assert chart["encoding"]["y"]["title"] == "Chats"
    timeline = result.timeline()
    assert [row[3] for row in timeline.rows] == [4, 4, 4]
    assert timeline.columns[-1].type == "BIGINT"
    assert "Assigned units" in timeline.warnings[-1]
    assert TopicResult.model_validate_json(result.model_dump_json()) == result


def test_label_only_changes_preserve_fit_and_signatures(prepared, installed):
    result = topics(prepared, options(), batch(prepared))
    hidden = topics(
        prepared,
        options(
            label_exclude_terms=[
                term.term for topic in result.topics for term in topic.terms
            ]
        ),
        batch(prepared),
    )
    assert hidden.topic_weights == result.topic_weights
    assert [topic.signature for topic in hidden.topics] == [
        topic.signature for topic in result.topics
    ]
    assert all(not topic.terms for topic in hidden.topics)
    assert len(hidden.charts) == 2


def test_keyword_diversity_preserves_fit_and_signatures(prepared, installed):
    result = topics(prepared, options(), batch(prepared))
    diverse = topics(prepared, options(keyword_diversity=0.7), batch(prepared))
    assert diverse.topic_weights == result.topic_weights
    assert diverse.provenance.request.controls.keyword_diversity == 0.7
    assert [topic.signature for topic in diverse.topics] == [
        topic.signature for topic in result.topics
    ]
    assert [topic.keywords for topic in diverse.topics] != [
        topic.keywords for topic in result.topics
    ]


def test_automatic_outliers_and_repeatability(prepared, installed):
    request = options(min_cluster_size=3, min_samples=2).model_copy(
        update={"topic_count": "auto"}
    )
    first = topics(prepared, request, batch(prepared))
    second = topics(prepared, request, batch(prepared))
    assert first.topic_weights == second.topic_weights
    assert first.topics == second.topics
    assert first.provenance.software["umap-learn"]
    assigned = sum(topic.matched_units or 0 for topic in first.topics)
    assert assigned + len(first.unclassified) == len(prepared.units)
    assert all(
        sum(weights[row] for weights in first.topic_weights.values()) <= 1
        for row in range(12)
    )


def test_automatic_small_selection_and_fixed_single_chat(prepared, installed):
    prepared.units = prepared.units[:1]
    request = options().model_copy(update={"topic_count": "auto"})
    with pytest.raises(AnalyticsError, match="at least 5"):
        topics(prepared, request, batch(prepared))
    fixed = topics(
        prepared, request.model_copy(update={"topic_count": 1}), batch(prepared)
    )
    assert fixed.topics[0].matched_units == 1
    assert fixed.topics[0].representative_units == [prepared.units[0].ref]


def test_excess_count_vocabulary_and_missing_embeddings(prepared, installed):
    with pytest.raises(AnalyticsError, match="distinct dialogue"):
        topics(
            prepared, options().model_copy(update={"topic_count": 4}), batch(prepared)
        )
    with pytest.raises(AnalyticsError, match="installed local embedding"):
        topics(prepared, options())
    for unit in prepared.units:
        unit.content = "orchard"
    with pytest.raises(AnalyticsError, match="two usable terms"):
        topics(prepared, options(), batch(prepared))
    for unit in prepared.units:
        unit.content = "the and of"
    with pytest.raises(AnalyticsError, match="no usable words"):
        topics(prepared, options(), batch(prepared))


def test_optional_dependency_error(prepared, monkeypatch):
    monkeypatch.setitem(sys.modules, "bertopic", None)
    with pytest.raises(AnalyticsError, match=r"mash-insights\[bertopic\]"):
        topics(prepared, options(), batch(prepared))


def test_automatic_validation_and_original_defaults():
    assert AnalysisOptions(action="topics").topic_count == 8
    assert not AnalysisOptions(action="topics").needs_embeddings()
    assert options().needs_embeddings()
    with pytest.raises(ValidationError, match="requires BERTopic"):
        AnalysisOptions(action="topics", topic_count="auto")
    assert options().model_copy(update={"topic_count": "auto"}).needs_embeddings()


def test_automatic_without_groups_preserves_all_evidence(prepared, installed):
    request = options(min_cluster_size=12, min_samples=12).model_copy(
        update={"topic_count": "auto"}
    )
    result = topics(prepared, request, batch(prepared))
    assert result.topics == []
    assert result.topic_weights == {}
    assert result.coverage.unclassified_units == 12
    assert [member.ref for member in result.unclassified] == [
        unit.ref for unit in prepared.units
    ]
    assert result.table().rows == []
    assert result.timeline().rows == []


def test_focus_excluding_every_unit_needs_no_fit(prepared):
    prepared.guidance = [
        Guidance(key="focus", content="different", fingerprint="focus")
    ]
    embeddings = batch(prepared)
    embeddings.vectors.append(
        EmbeddingVector(fingerprint="focus", values=[-1.0, -1.0, -1.0])
    )
    result = topics(
        prepared,
        options(focus=SemanticFocus(description="different", min_similarity=0.5)),
        embeddings,
    )
    assert result.score_kind == "assignment"
    assert result.topics == []
    assert result.units == []
    assert len(result.focus_excluded) == 12
    assert result.coverage.focus_excluded_units == 12


def test_sdk_entry_and_non_english_labels(snapshot, installed, monkeypatch):
    snapshot.messages[0].content = "日本語 データベース 検索"
    calls = []

    def embed(prepared, **kwargs):
        calls.append(prepared.units[0].ref)
        return batch(prepared)

    monkeypatch.setattr("mash.insights.analysis.runtime.embed", embed)
    with insights.connect(snapshot=snapshot) as session:
        result = session.topics(topic_count=1, controls=options().controls)
    assert calls == [UnitRef(source_id="laptop", chat_id="same-chat")]
    assert result.score_kind == "assignment"
    assert "日本語" in result.topics[0].keywords


def test_cold_worker_import_and_fit_do_not_connect_to_network(snapshot, installed):
    snapshot.messages[0].content = "orchard apple fruit"
    request = options().model_copy(update={"topic_count": 1})
    payload = AnalysisRequest(
        operation="analysis",
        snapshot=snapshot,
        request=request,
        embedding_batch=batch(prepare(snapshot, request)),
    )
    code = """
import socket
def deny(*args, **kwargs):
    raise AssertionError('Network access attempted')
socket.socket.connect = deny
socket.socket.connect_ex = deny
socket.create_connection = deny
from mash.insights.analysis.worker import main
main()
"""
    raw = invoke(
        [sys.executable, "-c", code],
        payload.model_dump_json().encode(),
        deadline=time.monotonic() + 90,
        cancel_event=None,
        maximum=1_000_000,
    )
    assert b'"score_kind":"assignment"' in raw
    assert b'"matched_units":1' in raw
