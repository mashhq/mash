"""Synthetic focused NMF/LDA full results from the actual retained Python core."""

import copy
import hashlib
import platform
import subprocess
from importlib.metadata import version
from pathlib import Path
from unittest.mock import patch

import orjson
from mash.insights.analysis.controls import SemanticFocus
from mash.insights.analysis.models import (
    AnalysisOptions,
    EmbeddingBatch,
    EmbeddingVector,
    Guidance,
    PreparedAnalysis,
)
from mash.insights.analysis.qualification import signature
from mash.insights.analysis.topic_fit import topics
from mash.insights.errors import AnalyticsError
from sklearn.metrics.pairwise import cosine_similarity
from threadpoolctl import threadpool_limits

ROOT = Path(__file__).resolve().parents[7]
OUTPUT = Path(__file__).with_name("goldens.json")
RUN_ID = "0123456789abcdef0123456789abcdef"
EXECUTED_AT = "2026-12-17T00:00:00+00:00"


def native_identity(result, algorithm: str):
    """Versioned engine identity changes content signatures, never weights."""
    result = result.model_copy(deep=True)
    if not result.units:
        recipe = f"{algorithm};no-fit;focus-excluded-all"
    else:
        features = "count" if algorithm == "lda" else "tfidf-sublinear-l2"
        method = (
            "lda-batch-vb50-as103-mt19937-v1"
            if algorithm == "lda"
            else "nmf-randomized-lu-nalgebra0.35.0-nndsvda-cd500-v1;nmf-zero-baseline-eps-v1"
        )
        recipe = (
            f"{features}-ucd15-nfkd-unicode-1-2gram-20000-english-conversational-v1"
            f"-stopwords-mindf1-maxdf1;feature-frequency-lexical-ties-v1;{method}"
            ";row-normalized;distinctive-labels-v1;broad-last-2.5x-v1"
        )
    result.provenance.algorithm = f"mash-rust-topic-v1;{recipe}"
    result.provenance.software = {"mash-server": "checked-against-running-crate"}
    if algorithm == "nmf" and result.units:
        result.provenance.software["nalgebra"] = "0.35.0"
    for topic in result.topics:
        topic.signature = signature(
            result.provenance.algorithm, result.units, result.topic_weights[topic.id]
        )
    return result.with_presentation()


def main() -> None:
    # Reuse the frozen synthetic source corpus, not its category algorithm or
    # expected result. The actual Python topics function computes every output.
    seed = orjson.loads(
        Path(__file__).parents[1].joinpath("categories/goldens.json").read_bytes()
    )["cases"][0]
    frozen = []
    for algorithm in ["nmf", "lda"]:
        for variant in [
            "keep-all",
            "keep-some",
            "exclude-all",
            "threshold-equality",
            "zero-vocabulary-row",
            "empty-original",
            "missing-batch",
            "invalid-identities",
            "zero-vector",
        ]:
            prepared = PreparedAnalysis.model_validate(copy.deepcopy(seed["prepared"]))
            options = AnalysisOptions.model_validate(copy.deepcopy(seed["options"]))
            options.controls.categories = []
            options.controls.topic_algorithm = algorithm
            options.topic_count = 2
            options.seed = 42
            options.controls.focus = SemanticFocus(
                description="Synthetic focus", min_similarity=0.5
            )
            prepared.guidance = [
                Guidance(key="focus", content="Synthetic focus", fingerprint="focus")
            ]
            if variant == "empty-original":
                prepared.units = []
            if variant == "zero-vocabulary-row":
                prepared.units[-1].content = "the and yes"
            vectors = [
                EmbeddingVector(
                    fingerprint=unit.fingerprint,
                    values=[1.0, 0.0]
                    if variant != "keep-some" or index < 6
                    else [0.0, 1.0],
                )
                for index, unit in enumerate(prepared.units)
            ]
            focus = [-1.0, 0.0] if variant == "exclude-all" else [1.0, 0.0]
            if variant == "threshold-equality":
                options.controls.focus.min_similarity = 0.0
                focus = [0.0, 1.0]
            vectors.append(EmbeddingVector(fingerprint="focus", values=focus))
            batch = EmbeddingBatch(
                vectors=vectors,
                dimensions=2,
                recipe="synthetic-focused-recipe",
                model="synthetic-focused-model",
                device="synthetic-focused-device",
            )
            if variant == "invalid-identities":
                batch.vectors[0].fingerprint = "wrong"
            if variant == "zero-vector":
                batch.vectors[0].values = [0.0, 0.0]
            if variant in {"empty-original", "missing-batch"}:
                batch = None
            row = {
                "name": f"{algorithm}-{variant}",
                "prepared": prepared.model_dump(mode="json"),
                "options": options.model_dump(mode="json"),
                "batch": batch.model_dump(mode="json") if batch is not None else None,
            }
            evidence = []

            def measured_similarity(*args, output=evidence, **kwargs):
                values = cosine_similarity(*args, **kwargs)
                output.append(values.tolist())
                return values

            with (
                threadpool_limits(limits=1),
                patch(
                    "mash.insights.analysis.topic_fit.cosine_similarity",
                    measured_similarity,
                ),
            ):
                try:
                    result = topics(prepared, options, batch)
                    result.run_id = result.provenance.run_id = RUN_ID
                    result.provenance.executed_at = EXECUTED_AT
                    row["expected"] = result.with_presentation().model_dump(mode="json")
                    row["native_expected"] = native_identity(
                        result, algorithm
                    ).model_dump(mode="json")
                except AnalyticsError as error:
                    row["error"] = {"code": error.code, "message": str(error)}
            row["python_evidence"] = evidence
            frozen.append(row)
    source = ROOT / "insights/src/mash/insights/analysis"
    OUTPUT.write_bytes(
        orjson.dumps(
            {
                "source_revision": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
                ).strip(),
                "python": platform.python_version(),
                "packages": {
                    name: version(name)
                    for name in ["numpy", "scipy", "scikit-learn", "orjson", "pydantic"]
                },
                "generator_sha256": hashlib.sha256(
                    Path(__file__).read_bytes()
                ).hexdigest(),
                "source_sha256": {
                    name: hashlib.sha256((source / name).read_bytes()).hexdigest()
                    for name in [
                        "topic_fit.py",
                        "semantic.py",
                        "fit_common.py",
                        "results.py",
                    ]
                },
                "cases": frozen,
            },
            option=orjson.OPT_INDENT_2,
        )
        + b"\n"
    )
    print(f"{len(frozen)} genuine focused cases -> {OUTPUT}")


if __name__ == "__main__":
    main()
