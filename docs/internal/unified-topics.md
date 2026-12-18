# One stored topic model for Mash

This is the design for mash-477u, not a description of completed behavior.
It replaces the separate annotation-topic and Insights semantic-clustering
systems. It does not reimplement BERTopic, HDBSCAN, SciPy, or numerical UMAP.
The December 17 decision and James's December 18 correction require this
replacement. Earlier library-parity work is superseded implementation work,
not an additional requirement or a prerequisite for this design.

## Decision

One service-owned topic hierarchy supplies the graph, analytical views,
report filters, Insights Themes and the map. A topic has one stable identity
and records its membership, parent, representation method and input recipe.
Filtering a period or machine changes the visible members and counts; it
does not fit a second topic model with different identities.

Dialogue produces base topics without annotations or a language-model key.
The existing Rust spherical-clustering implementation groups dialogue
embeddings. Grouped word counts produce c-TF-IDF keyword representations.
Annotations provide additional topic phrases and optional model-written
names that refine those same topics. They do not create a parallel catalog.
Model failure or opting out leaves usable keyword-labelled topics.

UMAP is a display transform in the browser, through exact-pinned `umap-js`
in a worker. Coordinates never determine memberships, stable IDs, hierarchy,
counts, or report filters. No server-side UMAP or density-clustering kernel
is needed for this model.

## What exists and what changes

The baseline inspected for this note is main `731e2f2c`.

| Existing responsibility | Reuse and required change |
| --- | --- |
| `mash-server/src/topics/cluster.rs` | Reuse its deterministic spherical k-means, existing centres as seeds, cohesion, splitting and outlier policy. Admit and cancel real numerical work; do not introduce a second clustering library. |
| `topics/build.rs` and `build/identity.rs` | Reuse hierarchy assembly and membership-overlap ID matching. Add a deterministic, keyless path for base and upper levels; current naming/grouping callbacks require a model. |
| `topics/update.rs` | Currently runs after annotation and reads only annotation phrases. Add canonical dialogue inputs and separate deterministic maintenance from opt-in annotation/model work. |
| `mash-history/src/history/topics.rs` | Reuse topic identities, parents, centroids and group ownership. Existing `PhraseKey` identifies a chat phrase, not a dialogue turn; do not pretend it already represents both. |
| `topics/writing.rs` | Reuse transactional publication and forget checks. Extend atomic publication to dialogue membership and the input revision; reject superseded builds. |
| Schema 53 and analytical topic views | Keep released definitions immutable. Add a monotonic migration for explicit dialogue membership, per-topic methods and freshness. Update restricted scoped views and graph readers together. |
| Insights analysis and reports | Read this hierarchy for topics. NMF/LDA execution is retired; preserve historical saved results and their original algorithm provenance. |

The existing hierarchy's build recipe records embedding and model/prompt
identities, but `TopicRow` has no per-topic representation method. The
current storage is therefore a foundation, not evidence that the new model
already exists. Choice subjects remain their existing separate facet; they
are not a second version of topic clustering.

## Inputs and one membership authority

Use canonical dialogue turns as bounded base evidence. Each derived input
names its group, machine, chat, stable turn and contributing message IDs,
canonical revision, text fingerprint and exact embedding recipe. Long inputs
use the existing bounded dialogue preparation; tool outputs remain excluded.
Neither uploaded text nor a browser-provided vector establishes authority.

Store dialogue membership beside the existing topics in PostgreSQL. Retain
annotation phrases with their existing chat/source identity and annotation
revision as refinement evidence. These are two kinds of evidence for the
same topic IDs, not two independent assignments of a chat to competing
models. A chat may contain turns in several topics; chat counts are distinct
chats, never phrase totals. Parent membership is the union of descendants.

Installed embedding models are required for new vector-based grouping, but
an LLM key is not. Never download a model during ingestion, reads or a build.
If embeddings are unavailable, expose measured coverage and the existing
usable hierarchy with truthful freshness, plus the explicit install step.
Do not silently substitute lexical clustering under an embedding recipe.

## Deterministic base and hierarchy

1. Prepare changed dialogue from committed canonical history, with masking,
   source identity and the same preparation recipe on every caller.
2. Reuse compatible cached vectors; embed only changed inputs through the
   existing bounded contract. Do not invalidate the search index for a
   history-schema change or create another search backend.
3. Use the existing spherical grouping/cohesion/split/outlier rules and a
   group-derived seed. Bound allocations and work; interrupted work never
   publishes a partial model. No reduction precedes grouping.
4. Compute grouped word counts and c-TF-IDF keyword labels. This small
   representation calculation is application logic, not a BERTopic port.
   Preserve tokenization, stopword and label-filter recipes explicitly.
5. Build upper levels with the same spherical grouping over child centroids,
   weighting by distinct underlying dialogue evidence. Derive their keyword
   labels from descendant evidence. Carry a lone child rather than duplicate
   it on a path. Upper levels work without model grouping calls.
6. Match old IDs using source-qualified member overlap. For the one-time
   annotation-to-dialogue transition, compare distinct `(machine, chat)`
   sets: old phrase keys do not identify turns. Apply the existing mutual
   half-overlap rule, with best overlaps first and each old ID used once.
   Ties resolve deterministically but are recorded as ambiguous for saved
   selections, rather than automatically moving their labels. Persist exact,
   merged, split and unresolved mappings; unmatched topics get new IDs.
   Subsequent builds match stable dialogue-unit memberships. Never infer
   correspondence from label similarity or invented phrase-to-turn spans.
7. Publish the hierarchy, membership, methods, recipe and input revision in
   one transaction. Certify the complete group source roster and every
   source revision, including empty, newly added and removed machines, plus
   embedding/preparation recipes and the expected hierarchy generation.
   Canonical writers and publication must share a transactional lock or
   equivalent compare-and-swap fence through commit. Rechecking and then
   releasing that fence before publication is insufficient. A changed
   certificate, tombstone or newer hierarchy refuses the old build; it must
   never overwrite a later generation or be reported current.

In the first unified version, annotation phrases refine representations
only: associate phrases with the dialogue topics evidenced by that chat's
memberships, then propose better terms, names and descriptions against the
current hierarchy revision. Ambiguous phrases remain unassigned refinement
evidence. They do not change dialogue centroids, membership or parentage.
Changed canonical dialogue or grouping/preparation/embedding recipes schedule
the deterministic membership rebuild; annotation changes do not. A future
annotation-influenced membership rule would require an
explicit design and recipe change. An old annotation must not erase a
keyless dialogue topic.
Keep existing model opt-in, estimates, caps, cancellation and single-attempt
rules. Reads never initiate paid requests or synchronously rebuild topics.

Derived work follows canonical ingestion and annotation changes outside the
read path, using concrete service operations and bounded admitted work.
Repeated notifications coalesce by source revision; no agent planner,
general workflow framework or second long-lived model runtime is introduced.

## Provenance, scopes and forgetting

Record grouping recipe separately from representation: keyword labels,
annotation-assisted labels, model-written names, or an explicit person
override. Keep the exact embedding/preparation/keyword versions, source
revision, membership generation and naming evidence. Never claim a model
wrote a keyword label, or label spherical clustering as HDBSCAN/BERTopic.

All surfaces resolve selections through authenticated, masked service reads
and the restricted analytical views. Intersect membership before counting,
sampling or returning evidence. A broader topic is visible only with visible
descendants. A scoped view must not reveal keywords or names derived solely
from excluded histories. A saved opaque name is usable only when every
contributing naming source is within the selection; mixed in-scope and
out-of-scope evidence invalidates that name too. Otherwise derive scoped
keyword displays, keeping the topic ID unchanged. Regenerate centroids from
selected canonical members as well; do not return a global centroid that
encodes excluded history. Ancestor labels and vectors follow the same rule.

Forgetting removes dialogue inputs, memberships and annotation phrases,
invalidates affected keywords and names, and follows dependencies to parents,
charts, saved results and browser layout caches. Keep saved definitions and
paid work whose evidence remains valid. Publication racing a forget must
refuse or exclude the forgotten evidence in its transaction; delayed work
must never resurrect it. Staleness, unavailable naming and missing embeddings
are distinct states, not empty successful models.

## Ad-hoc clustering and existing reports

Do not retain a second ad-hoc semantic clustering system. “This selection”
filters the stored hierarchy and exposes its coverage; it does not mean
“fit a new model with exactly this many groups.” Semantic focus may narrow
visible evidence without changing stored assignments. Explicit categories
remain named analyses where required; none writes the catalog. NMF and LDA
are retired, including default legacy requests that omitted their algorithm.
Keep their wire vocabulary and absent-field interpretation while current and
previous clients and saved results still use it. Attempted fitting returns an
explicit retirement error; never substitute BERTopic or stored topics for it.
Reading historical results, charts and labels does not rerun or rename them.

Legacy BERTopic/HDBSCAN/UMAP or fixed semantic-count settings cannot simply
be renamed and executed as stored topics. Inventory the actual current and
previous client operations and saved definitions before cutover. Supply a
Rust adapter where the request really means reading selected topics; where
the requested computation is retired, return an explicit typed migration
result and offer the stored-topic definition through the normal revisioned
report workflow. Preserve original definitions, labels and source mappings;
never silently bind old labels to unrelated IDs or discard paid results.
Cover this method migration with actual legacy-client and report fixtures.
The protocol window and service-first rollout still apply. Removing Python
is gated on real supported clients using Rust, not a compatibility worker.

## Map

Return only bounded topic centroids recomputed from authorized selected
members and source-qualified member
metadata needed for the selected view. The dashboard worker sorts stable
IDs before fitting, uses a fixed seed and exact package/lockfile pin, and
keys its cache by membership generation, scope, recipe and parameters.
Cancel superseded workers and cap input/output memory. Missing or failed
layouts leave the topic list usable. Seeded layouts are reproducible for
the same inputs; incremental layouts are not promised to stay identical.
Reuse the same component for the later MCP App. No map computation changes
canonical assignments or exports private history to another service.

## Comparison informing this choice

[BERTopic hierarchical topics](https://maartengr.github.io/BERTopic/getting_started/hierarchicaltopics/hierarchicaltopics.html)
derive a potential hierarchy from topic-term representations, with merged
word counts informing representations at higher levels. Retain that useful
interpretability principle; its SciPy linkage and fitted BERTopic pipeline
are not required by Mash's persistent hierarchy.

[Clio](https://www.anthropic.com/research/clio) groups conversation facets,
describes clusters and arranges them in a hierarchy for exploration. Mash
already follows that structure in its annotation pipeline. Extend its
existing Rust implementation with keyless dialogue evidence and keyword
representations. Mash's authenticated private-history product is different
from Clio's aggregate research setting; do not claim Clio's anonymity
guarantees for Mash's identifiable, authorized evidence views.

## Implementation and acceptance order

1. Finish this design and replace the old parity inventory's dispositions
   that required reproducing the retired semantic libraries.
2. Port reflection facts/checks, reports/scopes and remaining chart behavior
   into the service. Preserve masking, restricted queries, citations, revision
   checks, time-zone/key identities, saved definitions and paid results.
3. Implement dialogue inputs, keyless hierarchy/labels and method provenance;
   migrate annotation refinements and all topic consumers to the one store.
   Verify seeded semantic fixtures, keyless builds, stable IDs, annotation
   refinement without duplication, scoped counts/labels and forget races.
4. Add the exact-pinned browser map and shared component. Verify determinism,
   worker cancellation, bounds and unchanged memberships.
5. Migrate saved report roots and supported callers, then remove the Python
   runtime/container, uv/Python downloads, install/uninstall commands, retired
   execution route when the protocol window permits, and Insights Python SDK,
   docs and packaging. Keep the independent history exporter SDK.

Existing old-stack port branches are not inputs to step 3. Preserve their
private artifacts for diagnosis without landing those implementations. Tests
for core privacy, scope, evidence and persistence remain requirements;
library-specific algorithm expectations need explicit retirement or method
migration, not a blanket claim that every Python result must be reproduced.
