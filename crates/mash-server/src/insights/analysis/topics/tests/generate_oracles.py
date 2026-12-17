"""Offline synthetic oracle; exact frozen source and locked CPython3.12 packages.

Arguments: repository containing the frozen revision, then output fixtures.json.
Uses stdlib JSON because this runs in an isolated pinned numerical interpreter
without adding packages. Rust tests consume committed JSON, never execute Python.
"""

import ast
import hashlib
import json
import platform
import subprocess
import sys
import unicodedata
import warnings
from pathlib import Path

import numpy as np
import scipy
import sklearn
from numpy.typing import NDArray
from scipy.sparse import csr_matrix
from sklearn.decomposition import NMF
from sklearn.decomposition._nmf import _update_coordinate_descent
from sklearn.exceptions import ConvergenceWarning
from sklearn.feature_extraction.text import (
    ENGLISH_STOP_WORDS,
    CountVectorizer,
    TfidfVectorizer,
)
from sklearn.utils import check_random_state

REVISION = "b65838daea1faebdd46723c224ceabb1b8950d48"
REPOSITORY = Path(sys.argv[1])
OUTPUT = Path(sys.argv[2])
EXPECTED = {"numpy": "2.5.5", "scipy": "1.18.1", "sklearn": "1.9.1"}
assert sys.version_info[:2] == (3, 12), sys.version
assert EXPECTED == {
    "numpy": np.__version__, "scipy": scipy.__version__, "sklearn": sklearn.__version__
}
SOURCES = {}


def source(path):
    text = subprocess.check_output(
        ["git", "-C", str(REPOSITORY), "show", f"{REVISION}:{path}"], text=True
    )
    SOURCES[path] = hashlib.sha256(text.encode()).hexdigest()
    return text


namespace = {
    "np": np, "NDArray": NDArray, "csr_matrix": csr_matrix,
    "ENGLISH_STOP_WORDS": ENGLISH_STOP_WORDS,
    "CountVectorizer": CountVectorizer, "TfidfVectorizer": TfidfVectorizer,
}
errors = "insights/src/mash/insights/errors.py"
exec(compile(source(errors), errors, "exec"), namespace)


def actual_nodes(path, wanted):
    tree = ast.parse(source(path), filename=path)
    nodes = []
    found = set()
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name in wanted:
            found.add(node.name)
            nodes.append(node)
        elif isinstance(node, ast.Assign):
            names = {t.id for t in node.targets if isinstance(t, ast.Name)} & wanted
            if names:
                found |= names
                nodes.append(node)
    assert found == wanted, (path, found, wanted)
    exec(compile(ast.Module(body=nodes, type_ignores=[]), path, "exec"), namespace)


actual_nodes("insights/src/mash/insights/analysis/fit_common.py", {
    "CONVERSATIONAL_FILLER", "STOP_WORDS_VERSION", "STOP_WORDS",
    "MAX_DOCUMENT_SHARE", "MIN_DOCUMENTS", "document_limits",
    "vocabulary_recipe", "vocabulary",
})
actual_nodes("insights/src/mash/insights/analysis/topic_fit.py", {"nmf_supported"})
actual_nodes("insights/tests/test_nmf_support.py", {"THEME_TEXTS", "OUTLIERS", "OUTLIER_IDS"})


def sparse(matrix):
    matrix = matrix.tocsr()
    return {
        "shape": list(matrix.shape), "indptr": matrix.indptr.tolist(),
        "indices": matrix.indices.tolist(), "data": matrix.data.tolist(),
    }


vocabulary_inputs = [
    ("unicode_boundaries_and_stopword_bridged_bigrams", [
        "Café naïve résumé ﬃ ＡＢＣ abc αβ 東京 _x a b 42 foo_bar",
        "cafe and rust rust Rust", "RUST then café", "the and just okay",
        "áb àb AB", "tool-code code_tool １２ ١٢",
    ]),
    ("sublinear_counts", ["rust rust rust storage", "rust storage storage", "tool"]),
    ("min_df_before_20", [f"shared pair{i % 5} token{i}" for i in range(19)]),
    ("min_df_at_20", [f"shared pair{i % 5} token{i}" for i in range(20)]),
    ("max_df_before_10", [f"common alpha{i % 3}" for i in range(6)] + ["beta delta"] * 3),
    ("max_df_at_10", [f"common alpha{i % 3}" for i in range(6)] + ["beta delta"] * 4),
    ("no_vocabulary", ["the and just okay", "a b c"]),
]
vocabulary_cases = []
for case_id, contents in vocabulary_inputs:
    limits = namespace["document_limits"](len(contents))
    case = {"id": case_id, "contents": contents, "limits": list(limits), "results": []}
    for counts in (False, True):
        result = {"counts": counts, "recipe": namespace["vocabulary_recipe"](
            counts=counts, limits=limits
        )}
        try:
            matrix, words = namespace["vocabulary"](contents, counts=counts, limits=limits)
            result.update({"words": words.tolist(), "matrix": sparse(matrix),
                           "usable": (matrix.getnnz(axis=1) > 0).tolist()})
        except namespace["AnalyticsError"] as error:
            result["error"] = {"code": error.code, "message": str(error)}
        case["results"].append(result)
    vocabulary_cases.append(case)


cd_inputs = [
    ("sparse_mixed_with_zero_row", [[1, 0, 2, 0], [0, 3, 0, 1], [0, 0, 0, 0]],
     [[0.2, 0.3], [0.4, 0.1], [0, 0]], [[1, 0, 0.2, 0], [0, 0.8, 0, 0.4]]),
    ("zero_component_hessian", [[1, 0], [0, 1]], [[0.2, 0], [0.3, 0]], [[0.4, 0.5], [0, 0]]),
    ("exact_zero_violation", [[2, 4], [3, 6]], [[2], [3]], [[1, 2]]),
    ("dense_positive", [[0.2, 0.7, 0.5], [1.1, 0.3, 0.8]],
     [[0.4, 0.2], [0.3, 0.7]], [[0.3, 0.2, 0.8], [0.1, 0.9, 0.4]]),
]
synthetic_rng = np.random.RandomState(7)
cd_inputs.append((
    "overlapping_high_rank_500_bound",
    synthetic_rng.uniform(0, 1, (20, 15)).tolist(),
    synthetic_rng.uniform(0, 1, (20, 14)).tolist(),
    synthetic_rng.uniform(0, 1, (14, 15)).tolist(),
))
cd_cases = []
for case_id, dense, w, h in cd_inputs:
    x = csr_matrix(np.asarray(dense, dtype=np.float64))
    case = {"id": case_id, "matrix": sparse(x), "initial_w": w, "initial_h": h, "fits": []}
    for limit in (1, 2, 8, 500):
        model = NMF(n_components=len(h), init="custom", solver="cd", beta_loss="frobenius",
                    tol=1e-4, max_iter=limit, alpha_W=0, alpha_H=0, l1_ratio=0,
                    shuffle=False, random_state=0)
        with warnings.catch_warnings(record=True) as caught:
            warnings.simplefilter("always", ConvergenceWarning)
            fitted_w = model.fit_transform(
                x, W=np.asarray(w, dtype=np.float64), H=np.asarray(h, dtype=np.float64)
            )
        fitted_h = model.components_
        case["fits"].append({
            "max_iter": limit, "tol": 1e-4, "n_iter": model.n_iter_,
            "w": fitted_w.tolist(), "h": fitted_h.tolist(),
            "half_squared_error": float(np.square(x.toarray() - fitted_w @ fitted_h).sum() / 2),
            "supported": namespace["nmf_supported"](x, fitted_w, fitted_h).tolist(),
            "warnings": [{"category": type(warning.message).__name__, "message": str(warning.message)}
                         for warning in caught],
        })
    step_w = np.asarray(w, dtype=np.float64)
    step_ht = np.asarray(np.asarray(h, dtype=np.float64).T, order="C")
    violations = []
    rng = check_random_state(0)
    for _ in range(2):
        vw = _update_coordinate_descent(x, step_w, step_ht, 0, 0, False, rng)
        vh = _update_coordinate_descent(x.T, step_ht, step_w, 0, 0, False, rng)
        violations.append({"w": float(vw), "h": float(vh), "total": float(vw + vh),
                           "after_w": step_w.tolist(), "after_h": step_ht.T.tolist()})
    case["first_two_projected_gradient_sweeps"] = violations
    cd_cases.append(case)


support_cases = []
x = csr_matrix(np.array([[0, 1], [1e-12, 1], [1e-7, 1], [1, 0]], dtype=np.float64))
for scale in (1e-20, 1.0, 1e20):
    w = np.array([[1e-49], [1e-12], [1e-7], [1]], dtype=np.float64) / scale
    h = np.array([[1, 0]], dtype=np.float64) * scale
    supported = namespace["nmf_supported"](x, w, h)
    assert supported.tolist() == [False, False, True, True]
    support_cases.append({"scale": scale, "matrix": sparse(x), "w": w.tolist(),
                          "h": h.tolist(), "supported": supported.tolist()})

reference_contents = namespace["THEME_TEXTS"] * 3 + namespace["OUTLIERS"]
reference_matrix, reference_words = namespace["vocabulary"](
    reference_contents, limits=namespace["document_limits"](len(reference_contents))
)
assert len(reference_contents) == 75
assert np.all(reference_matrix.getnnz(axis=1) > 0)
outlier_references = []
for seed in (0, 42):
    model = NMF(n_components=4, init="nndsvda", random_state=seed, max_iter=500)
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always", ConvergenceWarning)
        w = model.fit_transform(reference_matrix)
    supported = namespace["nmf_supported"](reference_matrix, w, model.components_)
    unsupported_ids = [str(i) for i in np.flatnonzero(~supported)]
    assert set(unsupported_ids) == namespace["OUTLIER_IDS"], unsupported_ids
    normalized = np.divide(w, w.sum(axis=1)[:, None], out=np.zeros_like(w),
                           where=supported[:, None])
    assert np.all(normalized[~supported] == 0)
    assert np.allclose(normalized[supported].sum(axis=1), 1)
    outlier_references.append({
        "seed": seed, "n_iter": model.n_iter_, "w": w.tolist(), "h": model.components_.tolist(),
        "supported": supported.tolist(), "unclassified_ids": unsupported_ids,
        "normalized_weights": normalized.tolist(), "warning_count": len(caught),
    })

result = {
    "source_revision": REVISION, "source_sha256": SOURCES,
    "python": platform.python_version(), "platform": platform.platform(), "packages": EXPECTED,
    "unicode_version": unicodedata.unidata_version,
    "thread_limit": 1, "provenance": "synthetic-only; actual AST-extracted source; supplied-factor CD",
    "stopwords": namespace["STOP_WORDS"], "vocabulary": vocabulary_cases,
    "coordinate_descent": cd_cases, "row_support": support_cases,
    "existing_75_unit_support_reference": {
        "contents": reference_contents, "matrix": sparse(reference_matrix),
        "words": reference_words.tolist(), "fits": outlier_references,
        "purpose": "Python reference only; randomized initialization not yet ported to Rust",
    },
    "limits": {"no_randomized_svd": True, "no_end_to_end_nmf_claim": True,
               "no_original_history": True, "no_models": True},
}
OUTPUT.write_text(json.dumps(result, separators=(",", ":"), allow_nan=False) + "\n")
print(f"Wrote {len(vocabulary_cases)} vocabulary, {len(cd_cases)} CD ×4 limits, "
      f"{len(support_cases)} support cases to {OUTPUT}")
