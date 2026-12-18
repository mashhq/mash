# Fixed-count numerical kernel evidence

This module implements centered Euclidean greedy-kmeans++ and Lloyd iterations.
It is currently compiled only for tests. It does not replace the semantic,
projection, BERTopic, source-authority or report-lineage wrappers by itself.
The engine recipe is
`mash-rust-kmeans-v1;greedy-kmeans++;mt19937;lloyd;init10;max_iter300;tol1e-4`.
Centers are means and are never normalized to unit length.

## Primary sources

The pinned reference is scikit-learn 1.9.1 with NumPy 2.5.5, SciPy 1.18.1,
threadpoolctl 3.8.0 and CPython 3.14.6. References use one OpenMP/BLAS thread.
The upstream Python implementation was read from the pinned installed wheel.
The missing Cython source was obtained from the exact upstream release:

- [KMeans Python](https://github.com/scikit-learn/scikit-learn/blob/1.9.1/sklearn/cluster/_kmeans.py):
  centering, population-variance tolerance, greedy seeding, shared RandomState,
  convergence, final reassignment and best-run selection.
- [Dense Lloyd](https://github.com/scikit-learn/scikit-learn/blob/1.9.1/sklearn/cluster/_k_means_lloyd.pyx),
  SHA-256 `8aa6c66d2ea790d420c4da001e44c75f941a69c45c5953f9989ca7b1ed99f894`:
  assignment expression, first-minimum tie rule and center sums.
- [Common routines](https://github.com/scikit-learn/scikit-learn/blob/1.9.1/sklearn/cluster/_k_means_common.pyx),
  SHA-256 `bb3d175ac372c108ff38ccddb3f9868fde0a68ed18bae45f22e13cd5d7b41e82`:
  inertia, empty-center relocation, averaging and center shifts.

The full existing BSD notices remain in `../THIRD_PARTY_NOTICES.txt`.
The only RandomState changes are visibility: MT19937, uniforms, cached normals
and gamma sampling retain their bodies and draw order.

## Original and migrated expectations

`sklearn_1_9_1.json` is the original unmodified synthetic reference capture:
SHA-256 `cccc5289e53952eb859f380e15583d2d282c784486d69182bb788cdfe24993ce`.
It contains all 32 cases, 28 successful public fits and all 244 sequential
Lloyd runs. The other four cases retain the actual invalid-input errors.
Raw row-aligned labels, every center's IEEE bits (including unused centers),
inertia, iteration counts, chosen seed indices and best-run decisions remain
available; partitions are supplementary evidence only.

On the captured Linux x86-64 environment, all 28 fitted outputs and all 244
sequential runs match the original reference exactly: raw labels, every center
and inertia bit, iteration counts, chosen seed indices, centered initial
centers, selected run and each best-run replacement decision. The scaled
tolerance is also checked by IEEE bits. There are no fixture exceptions,
tolerances, label renamings or replacement goldens. In particular, seeds 0/42
on the overlapping fixtures retain their actual later winning runs 2/4.
The upstream relocation primitive separately checks the original weights
`[8,1,1]`, sums `[[-36],[10],[9.5]]` and unchanged row labels.

Mash's scalar Rust arithmetic is a versioned numerical engine. It does not
claim universal bit identity with BLAS, arbitrary upstream thread counts or
NumPy's unsorted argpartition relocation order. Its relocation policy visits empty
centers in increasing center order and selects descending original assignment
distance, breaking equal distances by greatest source-row index. It freezes
the initial empty-center list, subtracts relocated rows from old sums/weights,
does not mutate labels during relocation, and leaves coincident rows in place
when every assignment distance is zero. Same-partition selection requires a
bijection in both directions, including fits with unused centers.
NumPy does not sort the selected tail when several centers are empty: this
explicit v1 ordering can assign relocated rows to different center numbers
even without a distance tie, and later iterations can take a different path.
No such difference occurs in the retained reference cases.

## Work bounds

Admission counts actual borrowed input capacity plus the centered matrix,
means, row norms, current/next/best centers, current/previous/best labels,
initializer candidate buffers, weights, shifts, relocation scratch and label
mapping. Output moves the best buffers; it creates no extra numerical copy.
Buffers are reused over all ten runs, and no N-by-N matrix is constructed.
Dimension arithmetic is checked and heap reserves are fallible. Work checks
cover rows and feature scans, initializer candidates, assignments, relocation,
center updates and every iteration/run. Cancellation, timeout, nonfinite
arithmetic and budget failure return errors without a partial fit. The caller
must keep its admission permit and account for its other live data; this
workspace estimate is not a whole-process RSS limit.
