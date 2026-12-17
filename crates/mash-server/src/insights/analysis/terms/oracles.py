"""Synthetic display outputs from the installed locked Python implementation."""

from pathlib import Path
from typing import Any

import numpy as np
import orjson
from mash.insights.analysis.controls import AnalysisControls
from mash.insights.analysis.fit_common import (
    broad_topics,
    distinctive_labels,
    ranked_terms,
    terms,
)
from mash.insights.analysis.models import AnalysisOptions


def generate() -> dict[str, Any]:
    cases = []

    def add(
        name,
        scores,
        words,
        *,
        contents=(),
        controls=None,
        components=None,
        mixtures=None,
    ):
        controls = AnalysisControls(**(controls or {}))
        options = AnalysisOptions(action="topics", controls=controls)
        scores = np.array(scores, dtype=np.float64)
        words = np.array(words, dtype=str)
        components = np.array(
            components if components is not None else [scores], dtype=np.float64
        )
        mixtures = np.array(
            mixtures if mixtures is not None else [[1] * len(components)],
            dtype=np.float64,
        )
        keywords, measured = terms(scores, words, list(contents), options)
        cases.append(
            {
                "name": name,
                "scores": scores.tolist(),
                "words": words.tolist(),
                "contents": list(contents),
                "controls": controls.model_dump(),
                "components": components.tolist(),
                "mixtures": mixtures.tolist(),
                "ranked": [
                    ranked_terms(scores, words, list(contents), controls, limit=limit)
                    for limit in (0, 1, 2, 25)
                ],
                "keywords": keywords,
                "measured": [term.model_dump() for term in measured],
                "labels": distinctive_labels(
                    components, words, list(contents), options
                ),
                "broad": broad_topics(mixtures).tolist(),
            }
        )

    words = ["modelling", "topic modelling", "modelling python", "charts"]
    for diversity in (0, 0.6, 1):
        add(
            f"mmr-{diversity}",
            [10, 9, 9, 8],
            words,
            controls={"keyword_diversity": diversity},
        )
    add(
        "ties-40",
        [1] * 40,
        [f"term{i}" for i in range(40)],
        controls={"keyword_diversity": 1},
    )
    add("zeros", [0] * 4, words, components=[[0] * 4] * 3, mixtures=[[0] * 3])
    add(
        "exclusions",
        [10, 9, 8, 0],
        ["topic modelling", "modelling", "charts", "zero"],
        controls={"keyword_diversity": 1, "label_exclude_terms": ["topic"]},
    )
    add(
        "all-excluded",
        [10, 9, 8, 0],
        ["topic modelling", "modelling", "charts", "zero"],
        controls={
            "keyword_diversity": 1,
            "label_exclude_terms": ["topic", "modelling", "charts"],
        },
    )
    add(
        "casefold-mmr",
        [10, 9, 8, 7, 6],
        ["Straße", "STRASSE web", "ς σ", "Σ", "ﬃ"],
        controls={"keyword_diversity": 0.9},
    )
    add(
        "display-paths",
        [8, 7, 6, 5, 4],
        ["src", "STRASSE", "api", "index", "separate"],
        contents=["/src/Straße/api.rs ./index/config.toml"],
        controls={"label_exclude_paths": True},
    )
    add(
        "python-boundaries",
        [7, 6, 5, 4],
        ["ı", "İ", "apple_pie", "apple"],
        controls={"label_exclude_terms": ["i", "apple"]},
    )
    add(
        "exclusive-labels",
        [5, 4, 3, 2],
        ["shared", "apple", "database", "piano"],
        components=[[10, 8, 0, 0], [10, 0, 7, 0], [10, 0, 0, 6]],
    )
    add(
        "broad-equality",
        [1],
        ["one"],
        components=[[1]] * 8,
        mixtures=[[5, 2, 2, 2, 2, 1, 1, 1]],
    )
    add(
        "broad-above",
        [1],
        ["one"],
        components=[[1]] * 8,
        mixtures=[[6, 2, 2, 2, 1, 1, 1, 1]],
    )
    rng = np.random.default_rng(42)
    for index in range(20):
        count = 1 + index % 8
        components = rng.integers(0, 100, size=(count, 11)).astype(float)
        add(
            f"random-{index}",
            components[0],
            [f"word{number}" for number in range(11)],
            components=components,
            mixtures=rng.integers(0, 10, size=(7, count)),
            controls={"keyword_diversity": (index % 6) / 5},
        )
    return {
        "source_revision": "07cf5ebd8d2170710e2a4b23dd865e1bd72ab4e8",
        "python": __import__("platform").python_version(),
        "numpy": np.__version__,
        "cases": cases,
        # Exact bits avoid serde_json decimal parsing rounding the input oracle.
        "sums": [
            {
                "inputs": values.view(np.uint64).tolist(),
                "result": int(np.array(values.sum()).view(np.uint64)),
            }
            for count in (0, 1, 7, 8, 9, 15, 16, 127, 128, 129, 255, 257, 1000)
            for values in [np.power(2.0, rng.integers(-40, 50, size=count))]
        ],
    }


if __name__ == "__main__":
    Path(__file__).with_name("goldens.json").write_bytes(
        orjson.dumps(generate(), option=orjson.OPT_INDENT_2) + b"\n"
    )
