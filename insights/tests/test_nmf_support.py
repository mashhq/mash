"""Retired topic models decode historically but cannot start any fitting path."""

import pytest

from mash import insights
from mash.insights.analysis.models import AnalysisOptions, AnalysisRequest
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.topic_fit import topics
from mash.insights.analysis.worker import execute


@pytest.mark.parametrize("algorithm", [None, "nmf", "lda"])
@pytest.mark.parametrize("focused", [False, True])
def test_retired_topic_models_refuse_worker_sdk_and_direct_fit(
    dataset, analysis_session, algorithm, focused
):
    controls = insights.AnalysisControls()
    if algorithm is not None:
        controls.topic_algorithm = algorithm
    if focused:
        controls.focus = insights.SemanticFocus(description="synthetic guidance")
    options = AnalysisOptions(action="topics", controls=controls)
    assert options.controls.topic_algorithm == (algorithm or "nmf")
    # Shared stored schemas still round-trip their original interpretation.
    assert AnalysisOptions.model_validate_json(options.model_dump_json()) == options
    prepared = prepare(dataset, options)
    for operation in (
        lambda: topics(prepared, options),
        lambda: execute(
            AnalysisRequest(operation="analysis", dataset=dataset, request=options)
        ),
    ):
        with pytest.raises(insights.AnalyticsError, match="retired") as caught:
            operation()
        assert caught.value.code == "invalid_options"
    with analysis_session(dataset=dataset) as session:
        with pytest.raises(insights.AnalyticsError, match="retired"):
            session.topics(controls=controls)


def test_retirement_does_not_remove_prepare_or_explicit_category_settings(dataset):
    options = AnalysisOptions(action="prepare")
    assert (
        execute(
            AnalysisRequest(operation="analysis", dataset=dataset, request=options)
        ).kind
        == "prepare"
    )
    options.action = "topics"
    options.controls.categories = [
        insights.AnalysisCategory(
            id="subject", name="Subject", description="Synthetic subject"
        )
    ]
    options.refuse_retired_topic_model()
    assert options.needs_embeddings()
