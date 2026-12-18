# Genuine cluster-result assembly

This staged module consumes the actual `Prepared`, `Options`, optional borrowed
`EmbeddingBatch`, run metadata and request `Work`. It returns the actual shared
`AnalysisResult::Clusters`. It is compiled only for tests until the service
caller activates it. Source authorization, installed-model ingress, final chart
presentation, HTTP errors and report lifecycle remain with that caller.

Supported numerical paths are fixed-count Euclidean KMeans over normalized
embeddings and automatic Euclidean HDBSCAN over normalized embeddings, with
genuine centered PCA coordinates. UMAP, t-SNE and semantic UMAP5 choices return
`Unsupported`; they must retain their genuine Python path until replaced.
They are never mapped to PCA or normalized density as substitutes.

## Preserved contracts

The authoritative existing Python sources are `analysis/fit.py`, `semantic.py`,
`cluster_labels.py`, `cluster_result.py` and `models.py`; their exact hashes are
retained in `goldens.json`. In particular:

- Missing embeddings precede originally empty selection for clustering. Focus
  excluding every original unit then bypasses count/size checks and fitting.
- Embeddings join exactly by prepared/guidance fingerprints. Retained rows are
  normalized before exact distinct counting; positive/negative zero compare
  equal, while near-equal rows remain distinct. Hash collisions always receive
  a complete numeric row-equality check.
- Fixed counts cannot exceed distinct retained rows. Explicit density minimum
  size/sample bounds are checked after focus, and actual automatic fits with
  more than 50 groups are refused. Default tiny selections retain genuine noise.
- Representatives recompute each group's centroid in the original normalized
  space and sort Euclidean distances stably. Returned KMeans centers and map
  coordinates are not used to rank evidence.
- Display labels fit actual sublinear, smooth-IDF, L2 TF-IDF across newline-
  joined group documents, without adaptive document-frequency pruning. Existing
  ranked terms apply exclusions, path matching and MMR to each group's original
  individual documents. Those text strings are moved temporarily and restored,
  never cloned as another dialogue corpus. Empty vocabulary keeps real groups.
- Group IDs, lexical membership sorting, representative ties, context refs,
  first-message IDs, projects, acknowledgement/focus exclusions, coverage and
  preparation changes retain their actual source identities and order.
- The provenance input fingerprint describes the original selection before
  focus. Requests are preserved. Embedding model, recipe and device are the
  supplied batch's real metadata. Numerical engine recipes are truthful Rust
  recipes; group signatures use that recipe independently of map projection.

Direct `AnalysisOptions` defaults to PCA. The existing Python SDK explicitly
sends UMAP for its default `Session.clusters` call; this difference must not be
erased when activating the dispatcher.

## Original reference and numerical migration evidence

`oracles.py` calls the actual retained Python `clusters` pipeline and
`semantic_inputs` with synthetic canonical-shaped data. Only run ID and wall
clock execution time are fixed, then actual Python presentation is reapplied.
The complete original results, including summary/map/groups charts, remain in
`goldens.json`. The fixture has 24 outcomes: 13 successes and 11 actual refusals.
It includes seeds 0/42, real grouped keywords/path exclusions/MMR, no vocabulary,
duplicate normalized rows, tiny/skipped maps, both focus-to-empty branches,
explicit density sizes, malformed embeddings and a real 102-point/51-tight-pair
HDBSCAN result refused for exceeding the 50-group cap.

The Rust comparison checks normalized embedding IEEE bits, every discrete
fitted field, row/group IDs and ordering, actual representatives and keywords,
coverage and complete provenance/source/request leaves. Original signatures
are checked with the original algorithm before computing the explicit Rust
engine signature; old saved signatures are not reused for new numerical fits.
Software metadata names only Mash and nalgebra when PCA actually fitted.
The parent presentation module independently owns the complete original chart
comparison. No original Python chart expectation is modified or discarded.

`pca_migration.json` records original and observed Linux x86-64 Rust IEEE pairs
for seven named cases and 64 exact member refs (106 differing coordinate leaves).
The largest observed absolute coordinate drift was
`4.440892098500626e-16`. These ordinary, unique-basis PCA fixtures use the existing
`1e-12` coordinate-only bound. Every other fitted field remains exact; skipped
projection coordinates remain exact by bits. The recorded Rust bits are measured
evidence, not a universal platform promise. Nonunique tied PCA subspaces retain
the genuine kernel's variance/subspace contract, documented in
`../projection/README.md`; no non-bijective membership or evidence-order change
is normalized away. Kernel evidence and limitations remain in
`../kmeans/REFERENCE.md` and the density module's retained references/migrations.

## Admission and cooperative work

Admission counts actual borrowed Batch capacity and metadata, source text and
metadata/output coexistence, normalized vectors, labels, numerical scratch,
PCA output, grouped vocabulary, term selection, representative/signature scratch
and retained result strings. Guidance is released after focus and before fit.
Kernel-specific simultaneous allocation checks receive a reduced allowance for
the other live data. Dimensions/arithmetic are checked and large explicit heap
reserves are fallible. Work checks cover hashing/equality, fitting, grouping,
representatives, vocabulary/display work and result assembly. The caller must
retain the request permit through real work; this is not a whole-process RSS
guarantee. The finite-iteration nalgebra SVD has no internal cancellation hook;
its before/after checks and retained admission remain explicit.

No database protocol, acknowledgement, source revision or concurrency state
machine is changed by this sequential assembly slice.
