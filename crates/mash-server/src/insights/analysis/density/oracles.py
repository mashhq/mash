"""Freeze real sklearn HDBSCAN phases on bounded synthetic vectors only."""

import hashlib
import math
import platform
import struct
import subprocess
import time
import warnings
from dataclasses import dataclass
from importlib.metadata import version
from pathlib import Path
from typing import Literal

import numpy as np
import orjson
from numpy.typing import NDArray
from sklearn.cluster import HDBSCAN

# Pinned Cython reference modules ship no stubs; these are not product imports.
from sklearn.cluster._hdbscan import (
    _linkage,  # ty: ignore[missing-module-member]
    _reachability,  # ty: ignore[missing-module-member]
    _tree,  # ty: ignore[missing-module-member]
)
from sklearn.cluster._hdbscan import hdbscan as implementation
from sklearn.metrics import DistanceMetric
from sklearn.neighbors import NearestNeighbors
from threadpoolctl import threadpool_limits

ROOT = Path(__file__).resolve().parents[6]
OUTPUT = Path(__file__).with_name("goldens.json")
Number = float | Literal["+inf", "-inf", "nan"]


@dataclass(frozen=True)
class Case:
    name: str
    vectors: list[list[float]]
    minimum: int
    samples: int
    normalized: bool = False


def number(value: float) -> Number:
    if math.isnan(value):
        return "nan"
    if math.isinf(value):
        return "+inf" if value > 0 else "-inf"
    return value


def records(array: NDArray) -> list[dict[str, int | Number]]:
    assert array.dtype.names is not None
    return [
        {
            name: number(float(row[name]))
            if array.dtype[name].kind == "f"
            else int(row[name])
            for name in array.dtype.names
        }
        for row in array
    ]


def partition(labels: NDArray) -> list[list[int]]:
    return sorted(
        [
            np.flatnonzero(labels == label).tolist()
            for label in sorted(set(labels))
            if label >= 0
        ],
        key=lambda row: row[0],
    )


def fixtures() -> list[Case]:
    rng = np.random.RandomState(42)
    blobs = np.vstack(
        [
            rng.normal((-3.0, 0.0), 0.08, (7, 2)),
            rng.normal((3.0, 0.0), 0.15, (9, 2)),
            [[0.0, 4.0], [0.0, -4.0]],
        ]
    ).tolist()
    nested = np.vstack(
        [
            rng.normal((-2.0, -0.2), 0.02, (6, 2)),
            rng.normal((-2.0, 0.2), 0.02, (6, 2)),
            rng.normal((2.0, 0.0), 0.2, (9, 2)),
            [[0.0, 5.0]],
        ]
    ).tolist()
    island = [[1.0, 0.0, 0.0]] * 4 + [[0.0, 1.0, 0.0]] * 4 + [[0.0, 0.0, 1.0]]
    grid = [[float(x), float(y)] for x in range(3) for y in range(3)]
    ring = [
        [math.cos(i * math.tau / 12), math.sin(i * math.tau / 12)] for i in range(12)
    ]
    rows = [
        Case("raw-two-densities-and-noise", blobs, 3, 2),
        Case("raw-nested-density", nested, 3, 2),
        Case(
            "raw-five-dimensional-shared-kernel",
            [row + [0.0, 0.0, 0.0] for row in nested],
            3,
            2,
        ),
        Case("raw-one-dimensional", [[row[0]] for row in blobs], 3, 2),
        Case("normalized-distinct-density", blobs, 3, 2, True),
        Case("normalized-duplicate-islands", island, 3, 2, True),
        Case("raw-identical-zero", [[0.0, 0.0]] * 6, 2, 2),
        Case("normalized-identical", [[1.0, 0.0]] * 6, 2, 2, True),
        Case("grid-many-equal-distances", grid, 2, 2),
        Case("ring-near-equal-distances", ring, 3, 2, True),
        Case("two-points", [[0.0, 0.0], [1.0, 0.0]], 2, 2),
        Case("one-point-error", [[1.0, 0.0]], 2, 1),
        Case("empty-error", [], 2, 1),
        Case("minimum-exceeds-count-kernel-all-noise", blobs[:5], 6, 2),
        Case("samples-exceeds-count-error", blobs[:5], 2, 6),
        Case("minimum-cluster-size-one-error", blobs, 1, 2),
        Case("minimum-samples-zero-error", blobs, 3, 0),
        Case(
            "collinear-bridge",
            [[x, 0.0] for x in [-3.0, -2.99, -2.98, -1.0, 0.0, 1.0, 2.98, 2.99, 3.0]],
            3,
            2,
        ),
        Case(
            "signed-zero-duplicates",
            [[0.0, -0.0], [-0.0, 0.0], [1.0, 0.0], [1.0, -0.0], [4.0, 0.0], [4.0, 0.0]],
            2,
            1,
        ),
    ]
    for samples in [1, 2, 3, 5, len(blobs)]:
        rows.append(Case(f"samples-{samples}-including-self", blobs, 3, samples))
    for minimum in [2, 3, 5, len(blobs)]:
        rows.append(Case(f"minimum-{minimum}", blobs, minimum, 2))
    for name, permutation in [
        ("reverse", list(reversed(range(len(island))))),
        ("interleave", [0, 4, 1, 5, 2, 6, 3, 7, 8]),
    ]:
        rows.append(
            Case(
                f"duplicate-islands-{name}",
                [island[i] for i in permutation],
                3,
                2,
                True,
            )
        )
    for candidate in [0.0, np.nextafter(0.0, 1.0), 1e-12]:
        epsilon = float(candidate)
        rows.append(
            Case(
                f"near-duplicate-{float(epsilon).hex()}",
                [
                    [0.0, 0.0],
                    [epsilon, 0.0],
                    [0.0, epsilon],
                    [1.0, 0.0],
                    [1.0, epsilon],
                    [1.0 + epsilon, 0.0],
                ],
                2,
                2,
            )
        )
    return rows


def fit(data: NDArray, case: Case, algorithm: str, selection: str = "eom"):
    return HDBSCAN(
        min_cluster_size=case.minimum,
        min_samples=case.samples,
        metric="euclidean",
        n_jobs=1,
        copy=True,
        algorithm=algorithm,
        cluster_selection_method=selection,
        allow_single_cluster=False,
    ).fit(data)


def generate(case: Case) -> dict:
    data = np.asarray(case.vectors, dtype=np.float64)
    if not case.vectors:
        data = np.empty((0, 2), dtype=np.float64)
    if case.normalized:
        data = data / np.linalg.norm(data, axis=1)[:, None]
    result = {
        "name": case.name,
        "vectors": case.vectors,
        "normalized": case.normalized,
        "dimensions": data.shape[1],
        "fitting": data.tolist(),
        "fitting_bits": [
            [struct.unpack(">Q", struct.pack(">d", x))[0] for x in row] for row in data
        ],
        "min_cluster_size": case.minimum,
        "min_samples": case.samples,
    }
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        try:
            model = fit(data, case, "auto")
        except ValueError as error:
            result["error"] = {"type": type(error).__name__, "message": str(error)}
            return result
    result["warnings"] = [str(warning.message) for warning in caught]
    labels = model.labels_
    condensed = _tree._condense_tree(model._single_linkage_tree_, case.minimum)
    reconstructed, probabilities = _tree.tree_to_labels(
        model._single_linkage_tree_, case.minimum, "eom", False, 0.0, None
    )
    assert np.array_equal(reconstructed, labels)
    assert np.array_equal(probabilities, model.probabilities_, equal_nan=True)
    nearest = (
        NearestNeighbors(
            n_neighbors=case.samples, algorithm="kd_tree", metric="euclidean"
        )
        .fit(data)
        .kneighbors(data)[0][:, -1]
    )
    distances = DistanceMetric.get_metric("euclidean").pairwise(data)
    mutual = np.maximum(np.maximum(nearest[:, None], nearest[None, :]), distances)
    actual_mutual = _reachability.mutual_reachability_graph(
        distances.copy(), min_samples=case.samples
    )
    assert np.array_equal(actual_mutual, mutual)
    mst = _linkage.mst_from_data_matrix(
        data, np.ascontiguousarray(nearest), DistanceMetric.get_metric("euclidean"), 1.0
    )
    assert np.array_equal(implementation._process_mst(mst), model._single_linkage_tree_)
    result["expected"] = {
        "labels": labels.tolist(),
        "partition": partition(labels),
        "noise": np.flatnonzero(labels < 0).tolist(),
        "probabilities": [number(float(value)) for value in model.probabilities_],
        "core_distances": nearest.tolist(),
        "mutual_reachability": mutual.tolist(),
        "mst": records(mst),
        "mst_sorted": records(mst[np.argsort(mst["distance"])]),
        "single_linkage": records(model._single_linkage_tree_),
        "condensed_tree": records(condensed),
    }
    comparisons = {}
    for algorithm, selection in [
        ("kd_tree", "eom"),
        ("brute", "eom"),
        ("auto", "leaf"),
    ]:
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            other = fit(data, case, algorithm, selection)
        comparisons[f"{algorithm}-{selection}"] = {
            "labels": other.labels_.tolist(),
            "partition": partition(other.labels_),
            "noise": np.flatnonzero(other.labels_ < 0).tolist(),
            "same_labels": bool(np.array_equal(labels, other.labels_)),
            "same_partition": partition(labels) == partition(other.labels_),
        }
    repeated = fit(data, case, "auto")
    assert np.array_equal(repeated.labels_, labels)
    result["comparisons"] = comparisons
    return result


def main() -> None:
    started = time.monotonic()
    with threadpool_limits(limits=1):
        cases = [generate(case) for case in fixtures()]
    assert len({case["name"] for case in cases}) == len(cases)
    sklearn_source = Path(implementation.__file__).parent
    names = ["hdbscan.py", "_tree.pyx", "_linkage.pyx", "_reachability.pyx"]
    record = {
        "generator_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "cargo_lock_sha256": hashlib.sha256(
            (ROOT / "Cargo.lock").read_bytes()
        ).hexdigest(),
        "python": platform.python_version(),
        "packages": {
            name: version(name) for name in ["numpy", "scipy", "scikit-learn", "orjson"]
        },
        "source_revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip(),
        "mash_source_sha256": {
            name: hashlib.sha256(
                (ROOT / "insights/src/mash/insights/analysis" / name).read_bytes()
            ).hexdigest()
            for name in [
                "fit.py",
                "bertopic_fit.py",
                "semantic.py",
                "models.py",
                "controls.py",
            ]
        },
        "reference_source_sha256": {
            name: hashlib.sha256((sklearn_source / name).read_bytes()).hexdigest()
            for name in names
        },
        "reference_settings": {
            "library": "sklearn.cluster.HDBSCAN",
            "algorithm": "auto",
            "metric": "euclidean",
            "alpha": 1.0,
            "cluster_selection_method": "eom",
            "cluster_selection_epsilon": 0.0,
            "allow_single_cluster": False,
            "max_cluster_size": None,
            "n_jobs": 1,
            "copy": True,
        },
        "cases": cases,
    }
    OUTPUT.write_bytes(orjson.dumps(record, option=orjson.OPT_INDENT_2) + b"\n")
    receipt = {
        "cases": len(cases),
        "successful": sum("expected" in case for case in cases),
        "errors": sum("error" in case for case in cases),
        "nontrivial_multi_cluster": sum(
            len(case.get("expected", {}).get("partition", [])) >= 2 for case in cases
        ),
        "auto_brute_partition_differences": [
            case["name"]
            for case in cases
            if "comparisons" in case
            and not case["comparisons"]["brute-eom"]["same_partition"]
        ],
        "eom_leaf_partition_differences": [
            case["name"]
            for case in cases
            if "comparisons" in case
            and not case["comparisons"]["auto-leaf"]["same_partition"]
        ],
        "elapsed_seconds": time.monotonic() - started,
        "output_sha256": hashlib.sha256(OUTPUT.read_bytes()).hexdigest(),
    }

    print(orjson.dumps(receipt).decode())


if __name__ == "__main__":
    main()
