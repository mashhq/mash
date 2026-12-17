"""Synthetic pinned Python3.12 LDA oracle; no project runtime or history required.

Arguments: frozen-source repository, committed fixtures.json, output lda.json.
Uses stdlib JSON because this interpreter deliberately has no project SDK installed.
"""
import ast
import json
import subprocess
import sys
from pathlib import Path

import numpy as np
import scipy
import sklearn
from scipy.sparse import csr_matrix
from sklearn.decomposition import LatentDirichletAllocation
from sklearn.decomposition._lda import _update_doc_distribution
from sklearn.decomposition._online_lda_fast import _dirichlet_expectation_2d
from sklearn.feature_extraction.text import ENGLISH_STOP_WORDS, CountVectorizer, TfidfVectorizer

assert sys.version_info[:2] == (3, 12)
assert (np.__version__, scipy.__version__, sklearn.__version__) == ("2.5.5", "1.18.1", "1.9.1")
REVISION = "b65838daea1faebdd46723c224ceabb1b8950d48"
repository, fixture, destination = map(Path, sys.argv[1:])


def source(path):
    return subprocess.check_output(["git", "-C", str(repository), "show", f"{REVISION}:{path}"], text=True)


namespace = dict(np=np, csr_matrix=csr_matrix, ENGLISH_STOP_WORDS=ENGLISH_STOP_WORDS,
                 CountVectorizer=CountVectorizer, TfidfVectorizer=TfidfVectorizer)
exec(compile(source("insights/src/mash/insights/errors.py"), "errors.py", "exec"), namespace)
tree = ast.parse(source("insights/src/mash/insights/analysis/fit_common.py"))
wanted = {"CONVERSATIONAL_FILLER", "STOP_WORDS_VERSION", "STOP_WORDS", "MAX_DOCUMENT_SHARE",
          "MIN_DOCUMENTS", "document_limits", "vocabulary_recipe", "vocabulary"}
nodes = [node for node in tree.body if
         (isinstance(node, ast.FunctionDef) and node.name in wanted) or
         (isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in wanted for t in node.targets))]
exec(compile(ast.Module(body=nodes, type_ignores=[]), "fit_common.py", "exec"), namespace)


def sparse(matrix):
    return dict(shape=list(matrix.shape), indptr=matrix.indptr.tolist(), indices=matrix.indices.tolist(), data=matrix.data.tolist())


streams = []
for seed in (0, 42, 4_294_967_295):
    random = np.random.RandomState(seed)
    gamma = random.gamma(100.0, .01, 2000).tolist()
    mixed = [[float(random.normal()), float(random.gamma(100.0, .01))] for _ in range(100)]
    streams.append(dict(seed=seed, gamma=gamma, mixed=mixed,
                        integers=random.randint(0, 4_294_967_296, size=32, dtype=np.uint32).tolist()))

expectation_inputs = [[1e-12, 1e-6, .001, .1, 1.0, 5.99, 6.0, 100., 1e6], [1.] * 9]
expectations = np.exp(_dirichlet_expectation_2d(np.asarray(expectation_inputs))).tolist()
small = csr_matrix(np.asarray([[1, 0, 2, 0], [0, 3, 0, 1], [0, 0, 0, 0]], dtype=np.float64))
components = np.asarray([[.2, .3, .7, .1], [.8, .2, .1, .6]])
exp = np.exp(_dirichlet_expectation_2d(components))
estep = []
for seed in (None, 42):
    gamma, stats = _update_doc_distribution(small, exp, .5, 100, 1e-3, True,
                                           None if seed is None else np.random.RandomState(seed))
    estep.append(dict(seed=seed, gamma=gamma.tolist(), stats=(stats * exp).tolist()))

corpus = json.loads(fixture.read_text())["existing_75_unit_support_reference"]
counts, words = namespace["vocabulary"](corpus["contents"], counts=True,
                                       limits=namespace["document_limits"](75))
counts = counts[counts.getnnz(axis=1) > 0]
inputs = [("one_cell", csr_matrix([[2.]]), 1), ("sparse_zero_row", small, 2),
          ("symmetric", csr_matrix(np.asarray([[2, 0, 2], [0, 3, 0], [2, 0, 2]], dtype=np.float64)), 2),
          ("wide_counts", csr_matrix(np.asarray([[1, 2, 0, 0, 3], [0, 1, 3, 2, 0]], dtype=np.float64)), 2),
          ("tall_counts", csr_matrix(np.asarray([[1, 0], [0, 2], [3, 4], [1, 1], [0, 0]], dtype=np.float64)), 2),
          ("75_unit_reference", counts, 4)]
fits = []
for name, matrix, rank in inputs:
    for seed in (0, 42):
        for limit in (1, 2, 50):
            model = LatentDirichletAllocation(n_components=rank, learning_method="batch", random_state=seed,
                                              max_iter=limit, n_jobs=1)
            weights = model.fit_transform(matrix)
            fits.append(dict(id=name, matrix=sparse(matrix), rank=rank, seed=seed, iterations=model.n_iter_,
                             weights=weights.tolist(), components=model.components_.tolist()))
destination.write_text(json.dumps(dict(source_revision=REVISION, streams=streams,
    expectation_inputs=expectation_inputs, expectations=expectations, estep_matrix=sparse(small),
    estep_components=components.tolist(), estep=estep, words=words.tolist(), fits=fits),
    allow_nan=False, separators=(",", ":")) + "\n")
print(f"Wrote {len(streams)} streams, {len(estep)} E-steps and {len(fits)} LDA fits")
