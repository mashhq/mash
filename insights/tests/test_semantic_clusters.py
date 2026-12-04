"""Semantic density preserves evidence independently of display projection."""

import numpy as np
import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus
from test_controls import batch

from mash import insights
from mash.insights.analysis.fit import clusters
from mash.insights.analysis.models import AnalysisOptions, Projection
from mash.insights.analysis.selection import prepare


def memberships(result):
    return {member.ref.chat_id: member.cluster_id for member in result.membership}


def test_missing_controls_preserve_legacy_semantics():
    options = AnalysisOptions.model_validate_json('{"action":"clusters"}')
    assert options.controls.cluster_algorithm == "auto"
    assert options.controls.projection == "pca"
    assert Projection.model_validate_json("{}").fitted
    with pytest.raises(ValidationError, match="automatic group count"):
        AnalysisOptions(
            action="clusters",
            group_count=3,
            controls=insights.AnalysisControls(cluster_algorithm="semantic"),
        )


def test_semantic_groups_ignore_projection_and_preserve_sources(corpus, monkeypatch):
    from mash.insights.analysis import fit

    calls = []
    original = fit.reduce

    def tracked(vectors, dimensions, seed):
        calls.append(dimensions)
        return original(vectors, dimensions, seed)

    monkeypatch.setattr(fit, "reduce", tracked)
    controls = insights.AnalysisControls(
        cluster_algorithm="semantic", min_cluster_size=2, min_samples=2
    )
    options = AnalysisOptions(action="clusters", seed=42, controls=controls)
    prepared = prepare(corpus, options)
    embeddings = batch(prepared)
    pca = clusters(prepared, options, embeddings)
    assert calls == [5]
    options.controls.projection = "umap"
    umap = clusters(prepared, options, embeddings)
    assert calls == [5, 5, 2]
    assert memberships(pca) == memberships(umap)
    assert [group.signature for group in pca.clusters] == [
        group.signature for group in umap.clusters
    ]
    assert {member.ref.chat_id for member in umap.membership} == {
        unit.ref.chat_id for unit in prepared.units
    }
    assert len(umap.membership) == 9
    assert sum(group.unit_count for group in umap.clusters) + umap.ungrouped_count == 9
    assert umap.projection.method == "umap" and umap.projection.fitted
    assert "dimensions=5;metric=cosine;neighbors=8" in umap.provenance.algorithm
    assert "hdbscan-euclidean-umap5;min_cluster_size=2;min_samples=2" in (
        umap.provenance.algorithm
    )
    assert all(np.isfinite([member.x, member.y]).all() for member in umap.membership)
    repeated = clusters(prepared, options, embeddings)
    assert repeated.membership == umap.membership


def test_fixed_semantic_groups_ignore_umap_display(corpus):
    options = AnalysisOptions(action="clusters", group_count=3, seed=42)
    prepared = prepare(corpus, options)
    embeddings = batch(prepared)
    pca = clusters(prepared, options, embeddings)
    options.controls.projection = "umap"
    umap = clusters(prepared, options, embeddings)
    assert memberships(pca) == memberships(umap)
    assert [group.signature for group in pca.clusters] == [
        group.signature for group in umap.clusters
    ]


@pytest.mark.parametrize("count", [1, 2, 4])
def test_tiny_semantic_selection_retains_ungrouped_identity(corpus, count):
    options = AnalysisOptions(
        action="clusters",
        controls=insights.AnalysisControls(
            cluster_algorithm="semantic", projection="umap"
        ),
    )
    prepared = prepare(corpus, options)
    prepared.units = prepared.units[:count]
    embeddings = batch(prepared)
    for index, vector in enumerate(embeddings.vectors):
        vector.values = [1.0, float(index), 0.0]
    result = clusters(prepared, options, embeddings)
    assert not result.clusters
    assert result.ungrouped_count == count
    assert len(result.membership) == count
    assert all(
        member.ungrouped_reason in {"insufficient_units", "insufficient_variation"}
        for member in result.membership
    )
    assert "umap-5-skipped=insufficient_" in result.provenance.algorithm
    if count < 3:
        assert not result.projection.fitted
        assert result.projection.reason == "insufficient_units"
        assert all(member.x == member.y == 0 for member in result.membership)


def test_identical_embeddings_keep_all_identities_without_false_groups(corpus):
    options = AnalysisOptions(
        action="clusters",
        controls=insights.AnalysisControls(
            cluster_algorithm="semantic", projection="umap"
        ),
    )
    prepared = prepare(corpus, options)
    embeddings = batch(prepared)
    for vector in embeddings.vectors:
        vector.values = [1.0, 0.0, 0.0]
    result = clusters(prepared, options, embeddings)
    assert not result.clusters
    assert result.ungrouped_count == len(prepared.units)
    assert len(result.membership) == len(prepared.units)
    assert not result.projection.fitted
    assert result.projection.reason == "insufficient_variation"
    assert all(
        member.ungrouped_reason == "insufficient_variation"
        for member in result.membership
    )
    assert "umap-5-skipped=insufficient_variation" in result.provenance.algorithm


def test_two_distinct_embedding_values_preserve_duplicate_sources(corpus):
    options = AnalysisOptions(
        action="clusters",
        seed=42,
        controls=insights.AnalysisControls(
            cluster_algorithm="semantic", projection="umap"
        ),
    )
    prepared = prepare(corpus, options)
    embeddings = batch(prepared)
    for index, vector in enumerate(embeddings.vectors):
        vector.values = [1.0, float(index % 2), 0.0]
    first = clusters(prepared, options, embeddings)
    second = clusters(prepared, options, embeddings)
    assert first.membership == second.membership
    assert len(first.membership) == len(prepared.units)
    assert len({member.ref.chat_id for member in first.membership}) == len(
        prepared.units
    )
    assert all(np.isfinite([member.x, member.y]).all() for member in first.membership)


def test_group_relative_labels_keep_assignments_and_exclusions(corpus):
    options = AnalysisOptions(action="clusters", group_count=3)
    prepared = prepare(corpus, options)
    for unit in prepared.units:
        unit.content = "mash " + unit.content
    embeddings = batch(prepared)
    before = clusters(prepared, options, embeddings)
    assert all("mash" not in group.keywords[:3] for group in before.clusters)
    options.controls.label_exclude_terms = ["orchard", "database", "piano"]
    after = clusters(prepared, options, embeddings)
    assert memberships(before) == memberships(after)
    assert [group.signature for group in before.clusters] == [
        group.signature for group in after.clusters
    ]
    assert all(
        not any(term in keyword for term in options.controls.label_exclude_terms)
        for group in after.clusters
        for keyword in group.keywords
    )
