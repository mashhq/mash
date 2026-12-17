# Lexical numerical fixtures and engine migration

These are synthetic numerical contracts, not saved history or evidence that the
service has authorized a request. Run them with the repository's focused gate:

```bash
DEV_TARGET_DIR=/path/to/owned-target just iterate --package mash-server 'test(insights::numerical)'
```

The temporary numerical test module must be replaced by the real authorized
analysis caller before this implementation is treated as runtime support.

## Independent Python references

[generate_oracles.py](generate_oracles.py),
[generate_initialization.py](generate_initialization.py),
[generate_lda.py](generate_lda.py) and
[generate_discover.py](generate_discover.py) use CPython 3.12.13 with pinned
NumPy 2.5.5, SciPy 1.18.1 and scikit-learn 1.9.1. Their docstrings give arguments.
The numerical environment deliberately has no Mash Python SDK installed.
`generate_discover.py` extracts the actual numerical prefix of `discover` from
Mash revision `b65838daea1faebdd46723c224ceabb1b8950d48`, ending before broad
topic sorting. Original Python inputs and outputs remain in `discover.json`.

The original 75-unit NMF case, non-migrated discovery cases, all LDA cases,
fixed-initialization coordinate descent and random streams retain their Python
comparisons. The initialized rank-one `seven_power_iterations` seed 42 case has
one separately named near-stationary stopping exception: Rust takes 7 iterations
where Python takes 500, with equal objective and equivalent reconstruction,
support and memberships. Its test pins those measured properties; it does not
force Python's warning onto a converged Rust fit or change the stopping rule.

## Rust numerical recipe

[discover.rs](../discover.rs) returns engine `mash-rust-topic-v1`. Its recipe
records Unicode 15 normalization, the conversational stopword version, actual
document-frequency limits, lexical ordering for feature-frequency ties and the
actual numerical implementation:

- `nmf-randomized-lu-nalgebra0.35.0-nndsvda-cd500-v1`, with the existing
  zero-baseline epsilon support rule;
- `lda-batch-vb50-as103-mt19937-v1`, with the continuing legacy random stream.

These identify Rust implementations, not a Python runtime or scikit-learn
software identity. Rust NMF retains NNDSVDa, randomized SVD with LU power
normalization and cyclic coordinate descent with the same relative violation
criterion of `1e-4` and 500-iteration cap. LDA retains count features, 50 batch
variational passes, the AS103 expectation approximation and final ones-init
transform. Nothing in production selects a special algorithm by fixture name,
aligns topics to old outputs or changes a stopping rule to match Python counts.

## Five explicit migrated discovery fixtures

`discover_rust_v1.json` contains **captured Rust outputs**, not Python oracles.
Its factors, memberships, evidence and iteration counts were captured on Linux
x86-64 from the actual initialized kernels and discovery wrapper. Tests preserve
the primary Python references, compare the captured Rust engine contract, and
check independent support, finite reconstruction, convergence and narrow
per-case objective differences. No general coefficient tolerance was widened.

| Case and seed | Basis issue | Python / Rust iterations | Rust minus Python half-squared error |
|---|---|---:|---:|
| `removed_rows`, 42 | Nearly equal positive/negative NNDSVD split masses | 341 / 341 | 0 |
| `min_df_at_20`, 0 | Five singular values equal to 2 across the cutoff | 96 / 141 | +1.7943e-6 |
| `min_df_at_20`, 42 | Same tied subspace | 61 / 98 | +6.3558e-7 |
| `max_df_at_10`, 0 | Three singular values equal to sqrt(2) across the cutoff | 10 / 10 | -3.1900e-9 |
| `max_df_at_10`, 42 | Same tied subspace | 10 / 10 | -7.6397e-12 |

The `removed_rows` spectrum is approximately `[1.16726, 1, 0.79844]`; its
cutoff is not degenerate. The second NNDSVD split masses differ by about
1.7e-16. The two fits have objective `0.35403324612477727`; reflecting the
corpus's endpoint/feature symmetry aligns reconstruction to 5.6e-16. Without
that diagnostic reflection, reconstruction, memberships and evidence differ.
There is no production reflection or permutation.

The tied-cutoff cases have rank-two unconstrained objective lower bounds 6
and 2 respectively. Their captured Rust objective excesses are below 2.3e-6
and 4.1e-9. Both engines satisfy their unchanged stopping criterion; the tests
do not claim identical optima, reconstruction, topics or labels. Memberships
can differ by 1 and representative evidence can differ materially. Full
identical-Python-CSR controls reproduce the Rust results exactly, separating
these numerical basis choices from lexical construction defects.

## Storage and provenance boundary

The new engine/recipe namespace must feed new result signatures and truthful
software provenance. Existing stored Python results and their labels must remain
unchanged. This numerical module has no saved-result writer; preservation of
legacy saved results is an integration obligation for the later store consumer,
not a completed claim of these numerical tests.

[Retained upstream notices](../../THIRD_PARTY_NOTICES.txt) identify the exact
adapted NumPy, MT19937 and scikit-learn routines and include their complete
copyright and license notices. Distributions containing these translations
must carry that artifact in their accompanying materials.
