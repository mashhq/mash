"""Freeze real semantic preparation/centroid outputs with synthetic vectors."""

import copy
import platform
import random
import struct
from pathlib import Path
from typing import Any

import numpy as np
import orjson
from mash.insights.analysis.controls import AnalysisCategory, SemanticFocus
from mash.insights.analysis.models import (
    AnalysisOptions,
    EmbeddingBatch,
    EmbeddingVector,
    Guidance,
    PreparedAnalysis,
)
from mash.insights.analysis.semantic import category_vectors, semantic_inputs
from mash.insights.errors import AnalyticsError


def prepared() -> PreparedAnalysis:
    return PreparedAnalysis.model_validate(
        {
            "source_revision": "synthetic-revision",
            "unit": "turn",
            "text": "user",
            "sources": [],
            "warnings": ["original warning"],
            "excluded_undated_messages": 2,
            "excluded_automated_messages": 3,
            "coverage": {
                "selected_units": 3,
                "empty_units": 0,
                "eligible_units": 3,
                "sampled_out_units": 0,
                "attempted_units": 3,
                "focus_excluded_units": 17,
            },
            "units": [
                {
                    "ref": {
                        "source_id": "source",
                        "chat_id": f"chat-{index}",
                        "turn_id": str(index),
                    },
                    "title": f"Unit {index}",
                    "content": f"synthetic content {index}",
                    "fingerprint": f"unit-{index}",
                    "timestamps": [1000 + index],
                    "first_message_id": f"message-{index}",
                    "project": "project" if index != 2 else None,
                    "context_refs": [
                        {"source_id": "source", "chat_id": "context", "turn_id": "old"}
                    ],
                }
                for index in range(3)
            ],
        }
    )


def fixture(
    values: list[list[float]],
    *,
    focus: float | None = None,
    categories: list[list[list[float]]] | None = None,
) -> tuple[PreparedAnalysis, AnalysisOptions, EmbeddingBatch]:
    data = prepared()
    options = AnalysisOptions(action="topics", unit="turn")
    vectors = [
        EmbeddingVector(fingerprint=unit.fingerprint, values=values[index])
        for index, unit in enumerate(data.units)
    ]

    def guidance(key: str, vector: list[float]) -> None:
        fingerprint = f"guidance-{len(data.guidance)}"
        data.guidance.append(Guidance(key=key, content=key, fingerprint=fingerprint))
        vectors.append(EmbeddingVector(fingerprint=fingerprint, values=vector))

    if focus is not None:
        options.controls.focus = SemanticFocus(
            description="focus", min_similarity=focus
        )
        guidance("focus", [1.0] + [0.0] * (len(values[0]) - 1))
    for index, rows in enumerate(categories or []):
        category_id = f"category-{index}"
        options.controls.categories.append(
            AnalysisCategory(
                id=category_id,
                name=f"Category {index}",
                description="description",
                examples=[f"example {example}" for example in range(len(rows) - 1)],
            )
        )
        guidance(f"category:{category_id}:description", rows[0])
        for example, row in enumerate(rows[1:]):
            guidance(f"category:{category_id}:example:{example}", row)
    # Validate assignments above through the actual strict schema, not a surrogate.
    data = PreparedAnalysis.model_validate(data.model_dump())
    options = AnalysisOptions.model_validate(options.model_dump())
    batch = EmbeddingBatch(
        vectors=vectors,
        recipe="synthetic-recipe",
        model="synthetic-model",
        device="cpu",
        dimensions=len(values[0]),
    )
    return data, options, batch


def generate() -> dict[str, Any]:
    cases = []

    def add(
        name: str,
        data: PreparedAnalysis,
        options: AnalysisOptions,
        batch: EmbeddingBatch | None,
    ) -> None:
        before = data.model_dump(mode="json")
        case: dict[str, Any] = {
            "name": name,
            "input": before,
            "options": options.model_dump(mode="json"),
            "batch": batch.model_dump(mode="json") if batch is not None else None,
            "batch_bits": [
                [
                    struct.unpack(">Q", struct.pack(">d", value))[0]
                    for value in vector.values
                ]
                for vector in batch.vectors
            ]
            if batch is not None
            else None,
            "focus_bits": struct.unpack(
                ">Q", struct.pack(">d", options.controls.focus.min_similarity)
            )[0]
            if options.controls.focus is not None
            else None,
        }
        try:
            with np.errstate(over="ignore", under="ignore", invalid="ignore"):
                filtered, vectors, guidance, excluded = semantic_inputs(
                    data, options, batch
                )
                centers = (
                    category_vectors(options, guidance)
                    if options.controls.categories
                    else np.empty((0, vectors.shape[1]))
                )
                scores = np.clip(vectors @ centers.T, -1, 1)
            case["expected"] = {
                "prepared": filtered.model_dump(mode="json"),
                "vectors": vectors.tolist(),
                "guidance": [
                    {"key": key, "values": row.tolist()}
                    for key, row in guidance.items()
                ],
                "excluded": [member.model_dump(mode="json") for member in excluded],
                "centers": centers.tolist(),
                "scores": scores.tolist(),
            }
            case["error"] = None
        except AnalyticsError as error:
            case["expected"] = None
            case["error"] = error.code
        assert data.model_dump(mode="json") == before
        cases.append(case)

    values = [[3.0, 4.0, 0.0], [0.0, 2.0, 0.0], [-1.0, 0.0, 0.0]]
    add("source-order-normalized-signed", *fixture(values))
    data, options, batch = fixture(values)
    batch.vectors.reverse()
    add("shuffled-batch-preserves-source-order", data, options, batch)
    for threshold in (0.0, 0.6, 1.0):
        add(f"focus-threshold-{threshold}", *fixture(values, focus=threshold))
    for threshold in (float(np.nextafter(0.6, 0.0)), float(np.nextafter(0.6, 1.0))):
        add(f"focus-nextafter-{threshold}", *fixture(values, focus=threshold))
    add("all-focus-excluded", *fixture([[0.0, 1.0]] * 3, focus=1.0))
    add(
        "centroid-equal-description-examples",
        *fixture(
            values,
            categories=[
                [[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]],
                [[-1.0, 0.0, 0.0]],
            ],
        ),
    )
    add(
        "centroid-zero",
        *fixture(values, categories=[[[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]]]),
    )
    for multiplier in (1.0, 2.0, 4.0):
        add(
            f"centroid-epsilon-{multiplier}",
            *fixture(
                [[1.0, 0.0]] * 3,
                categories=[
                    [[1.0, 0.0], [-1.0, multiplier * float(np.finfo(float).eps)]]
                ],
            ),
        )
    for magnitude in (1e-300, 1e-162, 2e-162, 1e300, 1e308):
        add(
            f"norm-extreme-{magnitude}",
            *fixture([[magnitude, magnitude], [0.0, 1.0], [-1.0, 0.0]]),
        )
    add(
        "overflow-guidance-zero-centroid",
        *fixture([[1.0, 0.0]] * 3, categories=[[[1e300, 1e300]]]),
    )
    for dimensions in (1, 3, 8, 17, 128, 384):
        rng = random.Random(42 + dimensions)
        rows = [[rng.uniform(-1, 1) for _ in range(dimensions)] for _ in range(15)]
        add(
            f"signed-random-{dimensions}",
            *fixture(rows[:3], focus=0.35, categories=[rows[3:12], rows[12:]]),
        )
    data, options, batch = fixture(values, focus=0.6)
    duplicate = copy.deepcopy(data.guidance[0])
    duplicate.fingerprint = "other-focus"
    data.guidance.append(duplicate)
    batch.vectors.append(
        EmbeddingVector(fingerprint=duplicate.fingerprint, values=[0.0, 1.0, 0.0])
    )
    batch = EmbeddingBatch.model_validate(batch.model_dump())
    add("duplicate-guidance-key-last-value", data, options, batch)
    for kind in (
        "batch-duplicate",
        "missing",
        "extra",
        "dimension",
        "unit-duplicate",
        "guidance-duplicate",
        "zero",
        "none",
    ):
        data, options, batch = fixture(values, focus=0.35)
        if kind == "batch-duplicate":
            batch.vectors.append(copy.deepcopy(batch.vectors[0]))
        if kind == "missing":
            batch.vectors.pop()
        if kind == "extra":
            item = copy.deepcopy(batch.vectors[0])
            item.fingerprint = "extra"
            batch.vectors.append(item)
        if kind == "dimension":
            batch.vectors[0].values.pop()
        if kind == "unit-duplicate":
            data.units[1].fingerprint = data.units[0].fingerprint
        if kind == "guidance-duplicate":
            data.guidance[0].fingerprint = data.units[0].fingerprint
        if kind == "zero":
            batch.vectors[0].values = [0.0] * 3
        add(kind, data, options, None if kind == "none" else batch)
    return {
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "python": platform.python_version(),
        "numpy": np.__version__,
        "cases": cases,
    }


if __name__ == "__main__":
    Path(__file__).with_name("goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
