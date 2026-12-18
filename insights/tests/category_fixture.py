"""Supplied semantic inputs for real category evidence/chart tests, without models."""

from mash.insights.analysis.controls import AnalysisCategory, AnalysisControls
from mash.insights.analysis.fit import topics
from mash.insights.analysis.models import (
    AnalysisOptions,
    EmbeddingBatch,
    EmbeddingVector,
)
from mash.insights.analysis.selection import prepare


def controls():
    return AnalysisControls(
        categories=[
            AnalysisCategory(
                id="selection", name="Selection", description="Selected dialogue"
            )
        ]
    )


def batch(prepared):
    return EmbeddingBatch(
        recipe="supplied-category-test-v1",
        device="cpu",
        model="fixture",
        dimensions=2,
        vectors=[
            EmbeddingVector(fingerprint=item.fingerprint, values=[1.0, 0.0])
            for item in [*prepared.units, *prepared.guidance]
        ],
    )


def fit(dataset, options=None):
    if options is None:
        options = AnalysisOptions(action="topics", controls=controls())
    prepared = prepare(dataset, options)
    return topics(prepared, options, batch(prepared))
