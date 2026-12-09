"""Numerically unresolved fits retain source evidence without acquiring topic mass."""

import numpy as np
import pytest
from scipy.sparse import csr_matrix

from mash import insights
from mash.insights.analysis.models import AnalysisOptions, AnalysisRequest
from mash.insights.analysis.topic_fit import nmf_supported
from mash.insights.analysis.worker import execute
from mash.insights.models import Chat, Dataset, Message, Source, Turn

THEME_TEXTS = [
    "Create a database index to speed up SQL queries on the orders table.",
    "Debug the database transaction rollback and SQLite query planner.",
    "Optimize SQL joins between database tables using an index.",
    "Migrate the database schema and add a column to the SQL table.",
    "Explain SQLite database locking during concurrent transactions.",
    "Measure database query latency after adding the SQL index.",
    "Prune apple trees in the orchard before the spring growing season.",
    "Harvest ripe apples from the orchard and inspect the fruit trees.",
    "Water the apple orchard trees during the dry summer season.",
    "Protect orchard apple trees from insects and fruit disease.",
    "Plant new apple trees in the orchard with suitable spacing.",
    "Assess the orchard apple harvest and fruit yield per tree.",
    "Practice jazz piano chords and improvise over the melody.",
    "Arrange the jazz piano concert with rhythm and harmony.",
    "Learn jazz piano scales and melodic improvisation techniques.",
    "Record a jazz piano song with a new chord progression.",
    "Rehearse the piano jazz concert and improve musical phrasing.",
    "Transcribe jazz piano solos and analyze their harmonic structure.",
    "Observe distant galaxies through a telescope under the night sky.",
    "Calibrate the telescope camera to photograph stars and galaxies.",
    "Measure the orbit of a planet using astronomical observations.",
    "Plan telescope observations of nebulae and distant galaxies.",
    "Analyze stellar spectra and the brightness of distant stars.",
    "Track planetary motion across the night sky with a telescope.",
]
# Each outlier shares two words with another, so all three survive the
# two-document minimum without matching any theme.
OUTLIERS = [
    "Prepare a sourdough bread recipe with flour starter and wool tea towels.",
    "Knit wool socks using circular needles while reading the lease.",
    "Interpret the lease agreement clauses about baking bread in the flat.",
]
OUTLIER_IDS = {"72", "73", "74"}


@pytest.fixture
def nmf_corpus() -> Dataset:
    texts = THEME_TEXTS * 3 + OUTLIERS
    return Dataset(
        source_revision="nmf-negligible-fit",
        sources=[
            Source(
                id="test",
                node="test",
                revision=1,
                record_revision="r1",
                schema_version=68,
                coverage="complete",
            )
        ],
        chats=[
            Chat(source_id="test", id=str(i), agent="codex", project="fixture")
            for i in range(len(texts))
        ],
        turns=[
            Turn(
                source_id="test",
                id=str(i),
                chat_id=str(i),
                boundary="start",
                closed=True,
            )
            for i in range(len(texts))
        ],
        messages=[
            Message(
                source_id="test",
                id=f"message-{i}",
                chat_id=str(i),
                turn_id=str(i),
                ordinal=0,
                role="user",
                content=text,
                created_at=1735689600000 + i * 86400000,
            )
            for i, text in enumerate(texts)
        ],
    )


@pytest.mark.parametrize("scale", [1e-20, 1.0, 1e20])
def test_nmf_support_respects_precision_and_factorization_scale(scale):
    # The third input has a small, resolvable projection onto the component.
    # The fourth has a coefficient much smaller than a raw 1e-6 cutoff after
    # rescaling, although its reconstruction remains exact.
    matrix = csr_matrix([[0.0, 1.0], [1e-12, 1.0], [1e-7, 1.0], [1.0, 0.0]])
    components = np.array([[1.0, 0.0]]) * scale
    mixtures = np.array([[1e-49], [1e-12], [1e-7], [1.0]]) / scale
    assert nmf_supported(matrix, mixtures, components).tolist() == [
        False,
        False,
        True,
        True,
    ]


@pytest.mark.parametrize("curated", [False, True])
def test_typed_worker_retains_unresolved_units_in_other(nmf_corpus, curated):
    controls = insights.AnalysisControls()
    if curated:
        controls = insights.AnalysisControls(
            exclude_subagents=True,
            exclude_repeated_paragraphs=True,
            exclude_runtime_notices=True,
            exclude_paths=True,
            acknowledgement_mode="exclude",
            exclude_terms=["please", "thanks", "okay"],
            keyword_diversity=0.6,
            qualification=insights.TopicQualification(min_units=3, min_weight=0.2),
        )
    options = AnalysisOptions(
        action="topics",
        unit="turn",
        topic_count=4,
        seed=42 if curated else 0,
        controls=controls,
        timeline=insights.TimelineOptions(interval="day"),
    )
    request = AnalysisRequest(operation="analysis", dataset=nmf_corpus, request=options)
    result = execute(AnalysisRequest.model_validate_json(request.model_dump_json()))
    assert isinstance(result, insights.TopicResult)
    assert len(result.units) == result.coverage.analysed_units == 75
    assert result.coverage.unusable_units == 0
    assert result.coverage.unclassified_units == 3
    assert {unit.ref.chat_id for unit in result.unclassified} == OUTLIER_IDS
    assert all(unit.ref.source_id == "test" for unit in result.units)
    for index, unit in enumerate(result.units):
        total = sum(weights[index] for weights in result.topic_weights.values())
        assert total == pytest.approx(0 if unit.ref.chat_id in OUTLIER_IDS else 1)
    summary = result.other_summary()
    assert summary.unassigned_units == summary.other_units == 3
    assert summary.unaccounted_units == summary.filtering.unusable_units == 0
    assert summary.qualified_units == 72
    other = result.other_members(reason="unassigned")
    assert {member.ref.chat_id for member in other.members} == OUTLIER_IDS
    assert {member.first_message_id for member in other.members} == {
        f"message-{chat_id}" for chat_id in OUTLIER_IDS
    }
    assert "nmf-zero-baseline-eps-v1" in result.provenance.algorithm
    assert any(
        "Too little topic evidence to assign a theme to 3 turns." in text
        for text in result.warnings
    )
    timeline = result.project_timeline()
    evidence = {i for phase in timeline.phases for i in phase.unit_indices}
    assert {result.units[i].ref.chat_id for i in evidence}.isdisjoint(OUTLIER_IDS)
    assert timeline.coverage.analysed_units == timeline.coverage.dated_units == 75
    assert len(timeline.activity) == 75
    restored = insights.TopicResult.model_validate_json(result.model_dump_json())
    assert restored.other_summary() == summary
    assert restored.other_members(reason="unassigned") == other
    assert restored.project_timeline() == timeline


def test_public_sdk_applies_support_rule(nmf_corpus, analysis_session):
    with analysis_session(dataset=nmf_corpus) as session:
        result = session.topics(topic_count=4)
    assert result.other_summary().unassigned_units == 3
    assert len(result.units) == 75


def test_lda_preserves_normalized_posteriors(nmf_corpus):
    options = AnalysisOptions(
        action="topics",
        topic_count=4,
        controls=insights.AnalysisControls(topic_algorithm="lda"),
    )
    result = execute(
        AnalysisRequest(operation="analysis", dataset=nmf_corpus, request=options)
    )
    assert isinstance(result, insights.TopicResult)
    assert np.asarray(list(result.topic_weights.values())).sum(axis=0) == pytest.approx(
        np.ones(75)
    )
    assert "nmf-zero-baseline" not in result.provenance.algorithm
