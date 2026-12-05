"""Controls preserve evidence while changing explicit analytical choices."""

import numpy as np
import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus

from mash import insights
from mash.insights.analysis.cleaning import clean
from mash.insights.analysis.fit import clusters, topics
from mash.insights.analysis.models import (
    AnalysisOptions,
    AnalysisRequest,
    EmbeddingBatch,
    EmbeddingVector,
)
from mash.insights.analysis.qualification import qualify
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.worker import execute
from mash.insights.reports import Definition, ReportStore, refresh_report
from mash.insights.schema import describe_schema


def batch(prepared):
    vectors = []
    for unit in prepared.units:
        value = [0.0, 0.0, 0.0]
        value[int(unit.ref.chat_id) // 3] = 1.0
        vectors.append(EmbeddingVector(fingerprint=unit.fingerprint, values=value))
    for guidance in prepared.guidance:
        value = [0.0, 1.0, 0.0] if "database" in guidance.content else [1.0, 0.0, 0.0]
        vectors.append(EmbeddingVector(fingerprint=guidance.fingerprint, values=value))
    return EmbeddingBatch(
        vectors=vectors, recipe="fixture", device="cpu", model="fixture", dimensions=3
    )


@pytest.mark.parametrize(
    "settings",
    [
        {"exclude_terms": [" "]},
        {"exclude_terms": ["x" * 201]},
        {"category_threshold": float("nan")},
        {"category_threshold": 1.01},
        {"min_cluster_size": 1},
        {"min_samples": 0},
        {"focus": {"description": " ", "min_similarity": 0.2}},
    ],
)
def test_control_bounds(settings):
    with pytest.raises(ValidationError):
        insights.AnalysisControls.model_validate(settings)


def test_algorithm_conflicts_and_category_identity():
    with pytest.raises(ValidationError, match="fixed group"):
        AnalysisOptions(
            action="clusters",
            controls=insights.AnalysisControls(cluster_algorithm="kmeans"),
        )
    with pytest.raises(ValidationError, match="automatic group"):
        AnalysisOptions(
            action="clusters",
            group_count=3,
            controls=insights.AnalysisControls(cluster_algorithm="hdbscan"),
        )
    with pytest.raises(ValidationError, match="Density"):
        AnalysisOptions(
            action="clusters",
            group_count=3,
            controls=insights.AnalysisControls(min_samples=2),
        )
    category = insights.AnalysisCategory(
        id="database", name="Databases", description="database queries"
    )
    with pytest.raises(ValidationError, match="unique"):
        insights.AnalysisControls(categories=[category, category])
    with pytest.raises(ValidationError, match="Categories require"):
        AnalysisOptions(
            action="clusters", controls=insights.AnalysisControls(categories=[category])
        )


def test_cleanup_boundaries_repetition_and_canonical_subagents(corpus):
    boilerplate = (
        "This repeated instruction supplies identical background "
        "and directions for the delegated work."
    )
    for message in corpus.messages[:3]:
        message.content = (
            boilerplate
            + "\n\n"
            + message.content
            + " task tasks /home/james/project.py"
        )
    corpus.chats[8].is_subagent = True
    controls = insights.AnalysisControls(
        exclude_repeated_paragraphs=True,
        exclude_paths=True,
        exclude_terms=["task"],
        exclude_subagents=True,
    )
    prepared = prepare(
        corpus, AnalysisOptions(action="topics", controls=controls, sample_size=2)
    )
    assert prepared.coverage.subagent_excluded_units == 1
    assert prepared.coverage.selected_units == 9
    assert prepared.preparation_changes.repeated_paragraphs == 3
    assert prepared.preparation_changes.removed_paths == 3
    assert prepared.preparation_changes.removed_terms == 3
    full = prepare(corpus, AnalysisOptions(action="topics", controls=controls))
    assert all(boilerplate not in unit.content for unit in full.units)
    assert "tasks" in full.units[0].content
    assert "/home/" not in full.units[0].content
    assert full.units[0].first_message_id == "0"
    # Repeated turns from one chat cannot establish cross-chat boilerplate.
    values: dict[tuple[str, str, str | None], str] = {
        ("source", "chat", str(i)): boilerplate for i in range(3)
    }
    cleaned, changes = clean({key: [value] for key, value in values.items()}, controls)
    assert cleaned == values and changes.repeated_paragraphs == 0
    chat_schema = next(
        table for table in describe_schema().tables if table.name == "chats"
    )
    assert (
        next(
            column.type
            for column in chat_schema.columns
            if column.name == "is_subagent"
        )
        == "BOOLEAN"
    )


def test_empty_cleanup_and_label_only_preserve_membership(corpus):
    base = AnalysisOptions(action="topics", topic_count=3)
    before = topics(prepare(corpus, base), base)
    controls = insights.AnalysisControls(label_exclude_terms=["apple", "orchard"])
    options = base.model_copy(update={"controls": controls})
    after = topics(prepare(corpus, options), options)
    assert before.topic_weights == after.topic_weights
    assert before.provenance.input_fingerprint == after.provenance.input_fingerprint
    assert all(
        "apple" not in term.term and "orchard" not in term.term
        for topic in after.topics
        for term in topic.terms
    )
    corpus.messages[0].content = "apple"
    prepared = prepare(
        corpus,
        AnalysisOptions(
            action="preview",
            controls=insights.AnalysisControls(exclude_terms=["apple"]),
        ),
    )
    assert prepared.coverage.cleaned_empty_units == 1


def test_qualification_preserves_rejected_weights_and_source_support(corpus):
    base = AnalysisOptions(action="topics", topic_count=3)
    baseline = topics(prepare(corpus, base), base)
    options = base.model_copy(
        update={
            "controls": insights.AnalysisControls(
                qualification=insights.TopicQualification(
                    min_projects=2, min_weight=0.1
                )
            )
        }
    )
    result = topics(prepare(corpus, options), options)
    assert result.topic_weights == baseline.topic_weights
    assert not result.table().rows
    assert all(
        topic.qualification is not None and topic.qualification.status == "excluded"
        for topic in result.topics
    )
    assert len(result.unclassified) == 9
    assert (
        len(
            result.table(
                presentation=insights.AnalysisPresentation(show_excluded=True)
            ).rows
        )
        == 3
    )
    assert result.members(result.topics[0].id).members
    units = prepare(corpus, base).units[:3]
    for unit in units:
        unit.ref.chat_id = "same-chat"
    support = qualify(units, [1.0, 1.0, 1.0], options)
    assert (support.chats, support.days, support.projects, support.units) == (
        1,
        3,
        1,
        3,
    )


def test_lda_and_density_projection_options(corpus):
    options = AnalysisOptions(
        action="topics",
        topic_count=3,
        controls=insights.AnalysisControls(topic_algorithm="lda"),
    )
    first = topics(prepare(corpus, options), options)
    second = topics(prepare(corpus, options), options)
    assert first.topic_weights == second.topic_weights
    assert "count-" in first.provenance.algorithm
    assert np.allclose(np.array(list(first.topic_weights.values())).sum(axis=0), 1)
    grouped = AnalysisOptions(action="clusters", group_count=3)
    prepared = prepare(corpus, grouped)
    pca = clusters(prepared, grouped, batch(prepared))
    projected = grouped.model_copy(
        update={"controls": insights.AnalysisControls(projection="tsne")}
    )
    tsne = clusters(prepared, projected, batch(prepared))
    assert [member.cluster_id for member in pca.membership] == [
        member.cluster_id for member in tsne.membership
    ]
    assert tsne.projection.method == "tsne"
    assert tsne.projection.perplexity is not None and tsne.projection.perplexity < 9
    assert [group.signature for group in pca.clusters] == [
        group.signature for group in tsne.clusters
    ]
    bad = AnalysisOptions(
        action="clusters", controls=insights.AnalysisControls(min_cluster_size=10)
    )
    with pytest.raises(insights.AnalyticsError, match="sample"):
        clusters(prepared, bad, batch(prepared))


def category_controls():
    return insights.AnalysisControls(
        categories=[
            insights.AnalysisCategory(
                id="fruit",
                name="Fruit growing",
                description="orchard fruit",
                examples=["apple harvest"],
            ),
            insights.AnalysisCategory(
                id="database", name="Database queries", description="database query"
            ),
        ],
        category_threshold=0.5,
    )


def test_category_scores_focus_and_unclassified_evidence(corpus):
    options = AnalysisOptions(action="topics", controls=category_controls())
    prepared = prepare(corpus, options)
    result = topics(prepared, options, batch(prepared))
    assert result.score_kind == "cosine_similarity"
    assert [topic.matched_units for topic in result.topics] == [3, 3]
    assert all(topic.weighted_units is None for topic in result.topics)
    assert {member.ref.chat_id for member in result.unclassified} == {"6", "7", "8"}
    assert result.coverage.unclassified_units == 3
    assert result.table().columns[-1].name == "matched_units"
    chart = result.timeline().visualization
    assert chart is not None and chart.type == "line"
    assert len(result.members("fruit", qualifying_only=False).members) == 9
    focus = options.model_copy(
        update={
            "controls": options.controls.model_copy(
                update={
                    "focus": insights.SemanticFocus(
                        description="database queries", min_similarity=0.8
                    )
                }
            )
        }
    )
    prepared = prepare(corpus, focus)
    focused = topics(prepared, focus, batch(prepared))
    assert focused.coverage.focus_excluded_units == 6
    assert {item.member.ref.chat_id for item in focused.focus_excluded} == {
        "0",
        "1",
        "2",
        "6",
        "7",
        "8",
    }
    assert focused.coverage.analysed_units == 3
    broken = batch(prepared)
    broken.vectors.pop()
    with pytest.raises(insights.AnalyticsError, match="identities"):
        topics(prepared, focus, broken)


def test_preview_guidance_sdk_refresh_and_presentation(
    corpus, monkeypatch, tmp_path, analysis_session
):
    options = AnalysisOptions(
        action="topics",
        controls=category_controls(),
        embeddings=insights.LocalEmbeddings(device="cpu"),
    )
    preview = execute(
        AnalysisRequest(
            operation="analysis",
            dataset=corpus,
            request=options.model_copy(update={"action": "preview"}),
        )
    )
    assert preview.kind == "preview" and preview.coverage.analysed_units == 0
    monkeypatch.setattr(
        "mash.insights.analysis.runtime.embed",
        lambda prepared, **kwargs: batch(prepared),
    )
    presentation = insights.AnalysisPresentation(
        labels=[insights.DisplayLabel(signature="category:fruit", label="Orchards")]
    )
    store = ReportStore(tmp_path)
    report = store.save(
        Definition(
            name="Categories", analysis=options, analysis_presentation=presentation
        )
    )
    with analysis_session(dataset=corpus) as session:
        result = session.topics(controls=category_controls())
        refreshed = refresh_report(store, report, session)
    assert result.topics[0].label == "Fruit growing"
    assert isinstance(refreshed.result, insights.TopicResult)
    assert refreshed.result.charts["summary"].rows[0][1] == "Orchards"
    assert refreshed.result.topics[0].label == "Fruit growing"
    assert refreshed.result.provenance.request.embeddings.device == "cpu"
    saved = store.get(report.id).definition.analysis
    assert saved is not None and saved.controls == options.controls
    cloud = (
        result.with_presentation(presentation).charts["wordcloud:fruit"].visualization
    )
    assert cloud is not None and cloud.title == "Orchards"
