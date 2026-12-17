"""Frozen discover numerical-prefix oracle; synthetic inputs and pinned Python3.12.

Arguments: frozen repository, committed fixtures.json, output discover.json.
No project SDK import; stdlib JSON supports the isolated numerical interpreter.
"""
import ast
import json
import subprocess
import sys
import warnings
from pathlib import Path
from types import SimpleNamespace

import numpy as np
import scipy
import sklearn
from scipy.sparse import csr_matrix
from sklearn.decomposition import NMF, LatentDirichletAllocation
from sklearn.decomposition._nmf import _initialize_nmf
from sklearn.utils.extmath import randomized_svd
from sklearn.exceptions import ConvergenceWarning
from sklearn.feature_extraction.text import ENGLISH_STOP_WORDS, CountVectorizer, TfidfVectorizer
from sklearn.metrics.pairwise import cosine_similarity

assert sys.version_info[:2] == (3, 12)
assert (np.__version__, scipy.__version__, sklearn.__version__) == ("2.5.5", "1.18.1", "1.9.1")
revision = "b65838daea1faebdd46723c224ceabb1b8950d48"
repository, fixtures, output = map(Path, sys.argv[1:])


def source(path):
    return subprocess.check_output(["git", "-C", str(repository), "show", f"{revision}:{path}"], text=True)


namespace = dict(np=np, csr_matrix=csr_matrix, ENGLISH_STOP_WORDS=ENGLISH_STOP_WORDS,
                 CountVectorizer=CountVectorizer, TfidfVectorizer=TfidfVectorizer,
                 NMF=NMF, LatentDirichletAllocation=LatentDirichletAllocation,
                 warnings=warnings, ConvergenceWarning=ConvergenceWarning,
                 cosine_similarity=cosine_similarity, NDArray=np.ndarray,
                 PreparedAnalysis=object, AnalysisOptions=object)
exec(compile(source("insights/src/mash/insights/errors.py"), "errors.py", "exec"), namespace)
tree = ast.parse(source("insights/src/mash/insights/analysis/fit_common.py"))
wanted = {"CONVERSATIONAL_FILLER", "STOP_WORDS_VERSION", "STOP_WORDS", "MAX_DOCUMENT_SHARE",
          "MIN_DOCUMENTS", "document_limits", "vocabulary_recipe", "vocabulary"}
nodes = [node for node in tree.body if
         (isinstance(node, ast.FunctionDef) and node.name in wanted) or
         (isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id in wanted for t in node.targets))]
exec(compile(ast.Module(body=nodes, type_ignores=[]), "fit_common.py", "exec"), namespace)
tree = ast.parse(source("insights/src/mash/insights/analysis/topic_fit.py"))
support = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == "nmf_supported")
discover = next(node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == "discover")
# Use the actual statements up to broad sorting, which belongs to result assembly.
end = next(i for i,node in enumerate(discover.body) if isinstance(node, ast.Assign)
           and any(isinstance(t, ast.Name) and t.id == "broad" for t in node.targets))
discover.body = discover.body[:end] + ast.parse("return units, mixtures, model.components_, evidence, model.n_iter_, bool(caught)").body
exec(compile(ast.fix_missing_locations(ast.Module(body=[support, discover], type_ignores=[])), "topic_fit.py", "exec"), namespace)
corpus = json.loads(fixtures.read_text())
inputs = [("75_unit_reference", corpus["existing_75_unit_support_reference"]["contents"], 4),
          ("removed_rows", ["alpha rust", "and just", "beta storage", "alpha storage"], 2),
          ("rank_one", ["alpha beta"]*3, 2),
          ("no_vocabulary", ["and just", "the okay"], 1),
          ("count_exceeds_usable", ["alpha rust", "and just", "beta storage", "alpha storage"], 4)]
for case in corpus["vocabulary"]:
    if case["id"] in ("min_df_before_20", "min_df_at_20", "max_df_before_10", "max_df_at_10"):
        inputs.append((case["id"], case["contents"], 2))
cases = []
for name, contents, count in inputs:
    for algorithm in ("nmf", "lda"):
        for seed in (0, 42):
            case = dict(id=name, contents=contents, algorithm=algorithm, seed=seed, count=count)
            prepared = SimpleNamespace(units=[SimpleNamespace(content=text, index=i) for i,text in enumerate(contents)])
            options = SimpleNamespace(topic_count=count, seed=seed, controls=SimpleNamespace(topic_algorithm=algorithm))
            try:
                units, weights, components, evidence, iterations, warning = namespace["discover"](prepared, options)
                _, words = namespace["vocabulary"](contents, counts=algorithm=="lda", limits=namespace["document_limits"](len(contents)))
                case.update(row_indices=[u.index for u in units], words=words.tolist(), weights=weights.tolist(),
                            components=components.tolist(), evidence=evidence.tolist(), iterations=iterations, warning=warning)
                if algorithm == "nmf":
                    matrix, _ = namespace["vocabulary"](contents, counts=False, limits=namespace["document_limits"](len(contents)))
                    matrix = matrix[matrix.getnnz(axis=1)>0]
                    model = NMF(n_components=count,init="nndsvda",random_state=seed,max_iter=500)
                    raw = model.fit_transform(matrix)
                    np.testing.assert_allclose(model.components_,components,rtol=0,atol=1e-14)
                    iw, ih = _initialize_nmf(matrix,count,init="nndsvda",random_state=seed)
                    _, singular, _ = randomized_svd(matrix,count,random_state=seed)
                    case.update(matrix=dict(shape=list(matrix.shape),indptr=matrix.indptr.tolist(),
                        indices=matrix.indices.tolist(),data=matrix.data.tolist()),raw_w=raw.tolist(),
                        initial_w=iw.tolist(),initial_h=ih.tolist(),singular=singular.tolist())
            except namespace["AnalyticsError"] as error:
                case.update(error=error.code, message=str(error))
            cases.append(case)
cosine_inputs = csr_matrix(np.asarray([[0, 0], [1e-20, 0], [3, 4]],dtype=np.float64))
cosine_components = np.asarray([[0, 0], [1e-20, 0], [3, 4]],dtype=np.float64)
output.write_text(json.dumps(dict(source_revision=revision, cases=cases,
    cosine=cosine_similarity(cosine_inputs,cosine_components).tolist()), allow_nan=False, separators=(",", ":"))+"\n")
print(f"Wrote {len(cases)} actual discover numerical-prefix cases and cosine boundary oracle")
