"""Synthetic initialization oracle using the frozen Python3.12 numerical environment.

Run with the same pinned interpreter/packages as generate_oracles.py. This script
uses stdlib JSON because it must run without adding packages to that environment.
Arguments: the committed fixtures.json, then the output initialization.json.
"""

import json
import sys
from pathlib import Path

import numpy as np
import scipy
import sklearn
from scipy.sparse import csr_matrix
from sklearn.decomposition import NMF
from sklearn.decomposition._nmf import _initialize_nmf
from sklearn.utils.extmath import randomized_svd

assert sys.version_info[:2] == (3, 12)
assert (np.__version__, scipy.__version__, sklearn.__version__) == (
    "2.5.5", "1.18.1", "1.9.1"
)


def sparse(matrix: csr_matrix) -> dict:
    return {
        "shape": list(matrix.shape), "indptr": matrix.indptr.tolist(),
        "indices": matrix.indices.tolist(), "data": matrix.data.tolist(),
    }


rng = np.random.RandomState(7)
inputs = [
    ("one_cell", csr_matrix([[2.0]]), 1),
    ("wide_positive", csr_matrix(rng.uniform(0, 1, (5, 9))), 3),
    ("tall_positive", csr_matrix(rng.uniform(0, 1, (9, 5))), 3),
    ("rank_deficient", csr_matrix([[1, 2, 0], [2, 4, 0], [0, 0, 0]]), 2),
    ("seven_power_iterations", csr_matrix(rng.uniform(0, 1, (25, 30))), 1),
]
frozen = json.loads(Path(sys.argv[1]).read_text())["existing_75_unit_support_reference"]
x = frozen["matrix"]
inputs.append(("75_unit_reference", csr_matrix(
    (x["data"], x["indices"], x["indptr"]), shape=x["shape"]
), 4))

cases = []
for name, matrix, rank in inputs:
    matrix = matrix.astype(np.float64)
    for seed in (0, 42):
        u, s, vt = randomized_svd(matrix, rank, random_state=seed)
        w, h = _initialize_nmf(matrix, rank, init="nndsvda", random_state=seed)
        model = NMF(n_components=rank, init="nndsvda", random_state=seed, max_iter=500)
        final_w = model.fit_transform(matrix)
        cases.append({
            "id": name, "seed": seed, "rank": rank, "matrix": sparse(matrix),
            "u": u.tolist(), "singular": s.tolist(), "vt": vt.tolist(),
            "w": w.tolist(), "h": h.tolist(), "final_w": final_w.tolist(),
            "final_h": model.components_.tolist(), "iterations": model.n_iter_,
        })

streams = []
for seed in (0, 42, 4_294_967_295):
    rng = np.random.RandomState(seed)
    integers = rng.randint(0, 4_294_967_296, size=1300, dtype=np.uint32).tolist()
    rng = np.random.RandomState(seed)
    streams.append({"seed": seed, "integers": integers, "normals": rng.normal(size=1301).tolist()})

destination = Path(sys.argv[2])
destination.write_text(json.dumps(cases, separators=(",", ":"), allow_nan=False) + "\n")
destination.with_name("random.json").write_text(json.dumps(streams, separators=(",", ":"), allow_nan=False) + "\n")
print(f"Wrote {len(cases)} initialization and {len(streams)} random-stream cases")
