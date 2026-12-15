# Native conversation records

Implementation contract for the native records restored from the improved
November 2 mash-recall behavior (`a4fa36279`). It defines the record model and
the requirements for storage, public tools, publication, archives, privacy and
plugin recall.

## Purpose and ownership

Records interpret Mash's agent history as decisions and preferences, and keep the notes a person asks an agent to save. They are not external content connectors or arbitrary objects.
Canonical chat messages remain the supporting evidence. PostgreSQL owns record
state, and retrieval never establishes acceptance or updates confirmations.

Each record has an opaque stable ID and an authoritative owner. Ownership is
independent of the physical database identity and survives identity-preserving
restoration. Authenticated service mutations enforce the owning machine. Group reads
aggregate records without choosing a winner by timestamp. Different owners may
hold contradictory records. Supersession and resolution initially require the
same owner and scope.

Scopes are typed: personal (within the owner namespace), repository (explicit
identity, not basename), local project (exact absolute path, not shared as a fleet
identity), or chat (owner plus chat ID). Evidence must belong to the requested
scope. Broadening scope is explicit. Supplied actor labels are attribution,
not authentication or proof of approval.

## Record state

Every revision has a statement, rationale where supplied, effective time where
known, recording time, attribution and quoted evidence. Unknown times stay
unknown. Candidate/established describes evidence review, separately from the
kind's lifecycle:

| Kind | Lifecycle | Additional information |
| --- | --- | --- |
| Decision | proposed, accepted, superseded, withdrawn | alternatives and consequences |
| Preference | active, superseded, withdrawn | conditions and exceptions |

Only established accepted decisions count as settled choices. Candidate records
never silently become established through reads, repeated extraction or
similarity. A decision to implement work
does not prove implementation; implementation evidence is recorded separately.

Corrections create revisions of the same record. Changed choices create new
identities with explicit supersession: A to B to A is three records. Corrections
do not inherit confirmations of the previous interpretation. Superseding creates
the successor and retires the predecessor in one transaction; conflicting
successors cannot both win. Similar statements are suggestions, never automatic
merges. Exact duplicates are reported/reused explicitly without manufacturing a
confirmation or resurrecting a retired choice.

## Evidence, privacy and retry

Evidence carries chat/message identity, exact quote and content fingerprint.
Short approvals cite both the proposal and the approval. Matching a quote proves
its presence, not semantic endorsement. User-role messages can contain injected
agent reports; agents must distinguish these and uncertain interpretations remain
candidates. Decisions/preferences presented as established need human support:
an endorsement counts only from a `user` message whose ingested `origin` is
`person`. A harness, notification, agent, program or schedule message may be
cited as context but cannot establish a record (`evidence.rs`); a session
endorsement citation prefers the person's message when both hold the quote.
Rows written before schema 24 default to `person` until reindexed, so stored
records keep their state.

Writes (`changes.rs`, `find_record_matches`) refuse record text that the output
credential detector (`redaction::credentials`) or the fixed model-control token
list (`redaction::control_token`) matches, in the statement, rationale,
`recorded_by` and detail lists. Quotes are exempt: they must equal history and
are masked on output. Archive import restores earlier bodies without this check.

A citation names a retained message, or a session plus a quote. A session
citation resolves inside the mutation transaction to the latest retained
message containing the quote; an endorsement matches only visible user dialogue
(`COALESCE(search_projection, content)`). Citations resolve against retained PostgreSQL messages inside the mutation
transaction. A session must identify one retained chat, and its quote must
match eligible canonical evidence. Missing history requires native ingestion
before the citation can be saved.

Ordinary source replacement preserves records and exposes changed/missing
evidence as stale. Evidence therefore has no cascading foreign key to messages.
Explicitly forgetting any cited chat removes the entire dependent record's text,
all revisions, evidence and confirmations. A content-free tombstone prevents
resurrection. Publication and archives must respect these removals. Private spans
are removed before storage using the current ingestion policy; output and
publication also apply their configured credential redaction.

Each mutation supplies an operation ID and expected revisions. The operation
receipt, request digest, mutation, links and any extraction checkpoint commit
atomically. Reusing an operation ID with a different request fails. A retry with
the same request returns the durable result. Receipts contain no copied prose.
All source checks and revision guards run inside the writer transaction.

Confirmations require distinct supporting source messages, attached to a specific
record revision. Retries, rereading and re-extracting the same evidence cannot
inflate confirmation history or recall rank. Historical extraction tracks source
fingerprints, not timestamps alone, and commits coverage with successful writes.
Old material imported later cannot supersede newer choices through ingestion order.

## Storage and transport

PostgreSQL stores records, typed revision documents, evidence, links,
confirmations, operation receipts and extraction checkpoints. Record-only
changes preserve the chat search certificate and its existing vectors.
References are checked against the final transaction state.

Reads select eligible owned records before decoding bounded history. Mutation
receipts and extraction checkpoints remain internal to the owner. Archives
retain the canonical memory state and remap ownership and links when importing
into a new machine.

The [PostgreSQL migration contract](database-migrations.md) defines schema
upgrades. Memory mutations and their receipts commit atomically in one
transaction, as other canonical mutations do.

### Record locks

A machine's records have a lock of their own (schema 47): its row in
`mash.record_state`, which holds the machine's `record_revision` and which
every writer of its records, reviews and record revision locks
(`history/locks.rs`). It is not the machine row, which ingestion holds from
its first statement to its commit: minutes for a very large source, during
which a save, even one citing a session indexed long before, used to wait
and fail at the 30-second lock limit. A save reads the messages it cites as
committed, so it neither waits for ingestion nor is waited for by it; a chat
the ingestion is rewriting is cited as it was last committed, and a later
change to the message shows as the evidence having changed, as it would
after the save.

The writers that conflict with both take both, the machine row first: a
chat's forget, which deletes the chat and the records citing it (a save
racing it either commits first and is purged, or waits and finds the chat
gone); an extraction, whose checkpoint names the chat's ingested version; an
archive import; and a retirement, whose delete of the machine deletes its
record state row. A review, a move and a record's own forget take record
locks only, in machine order; an agent's review also takes the reviewer's,
since its evidence is in the reviewer's chat. A transaction takes at most
one machine lock, its own, then record locks in machine order, then the
group's advisory lock. `protocol/RecordLocks.tla` checks a save, an
ingestion and a forget under these locks; `history/records/lock_tests.rs`
holds each against the others on PostgreSQL.

## Topic icons

A record body may carry `icon`, one name of a fixed list of 49
(`crates/mash-model/src/topic_icons.json`: name, label, group and the words
the nearest-label match reads). The file is the list's one source. Three
typed copies are each tested against it: `mash_model::topic_icon::TopicIcon`,
`ICONS` in `insights/src/mash/insights/reflection/icons.py`, and
`dashboard/src/lib/topicIcons.ts`, whose names come from the generated
contract. Agents send these names, so the list only grows; never remove or
rename one.

- **Write.** `Body::validate` refuses a name outside the list. The icon is
  part of the body's JSON, so it needed no migration, and it is not among the
  fields that make two records the same for duplicate detection.
- **Read.** A name this build does not know reads as `TopicIcon::Unknown`
  and is left out when the body is serialized, so a newer service's icon
  never breaks an older reader and is never passed on as `unknown`.
  Protocol 1 clients read the body strictly, so the service leaves `icon`
  out of their answers.
- **Fallback.** Only a reader that draws icons asks for one. The dashboard's
  record reads (`crates/mash-dash/src/history.rs`) call
  `core::icons::draw`, which fills `Record.icon` with the body's icon or the
  nearest label to the statement by the installed embedding model
  (all-MiniLM-L6-v2 through `load_search`, labels and texts embedded
  together, cosine, ties to the earlier of the list). Matches are kept in an
  in-process cache of 8192 texts for the models directory; nothing is stored,
  nothing is downloaded, and agents' reads never load a model for it.
  Without an installed model `Record.icon` stays empty and the dashboard
  draws the kind's own glyph.
- **Your month.** The writeup's topics, observations, tendencies, frictions,
  fixes, automations and questions each take an optional `icon`, and the
  writeup a `time_pattern_icon`. Mashy's instructions list the names; an
  unlisted one is a `field: problem` line for its one correction
  (`Writeup::icon_problems`, and `icons.problems` in the runtime when it
  saves). Format 2 is unchanged, and a month written before icons stays
  current: `reflection::draw_icons` fills what is missing with nearest labels
  when the page is shown, and the same for the records under **What you
  settled**, whose rows do not carry a saved icon because adding it would
  change every month's fingerprint. Areas are a fixed list with fixed icons
  in the dashboard (`reflectionTints.ts`).

## Agent interface and recall

Typed MCP operations call the Rust application core to record, revise, transition,
confirm, search/list and inspect history. Plugin hooks are bounded clients, never
an alternative record store. Session recall selects relevant established records
with a text budget and bounded confirmation/recency ranking. Candidates, conflicts
and stale evidence are labeled separately.

Preserve the improved file recall behavior: at most once per file/session, exact
project-relative file context, bounded results, a fail-open deadline and opt-out.
Preserve non-destructive duplicate suggestions and explicit supersession history.
Historical extraction is explicit, bounded and checkpointed; it does not silently
promote inferred decisions.

## Projects

GitHub #319, branch 1 (memory). A project's key is a repository address in
one spelling, `mash_model::project::address` (scheme, user, port, query,
trailing `/` and `.git` dropped, `host:owner/name` as `host/owner/name`, a
bare `owner/name` is GitHub's, ASCII lowercase), or a folder on one machine,
`machine:/path` (`project::folder`: forward slashes, no trailing slash, a
Windows drive path lowercased). There is no SQL twin: a group has tens of
distinct scopes, which are read and keyed in Rust.

Schema 32 adds two group-scoped tables and nothing to a chat or a record:

- `projects(group_id, key, name, colour, icon, …)`: the person's name, palette
  role (`chart-1`…`chart-8`) and topic icon for a key. Without a row a project
  is called after its repository or folder.
- `project_aliases(group_id, kind, node_id, value, project_key, source, …)`,
  unique on `(group_id, kind, node_id, value)`: this address (`node_id` empty)
  or folder belongs to that project. `source` is `detected` or `confirmed`. A
  confirmed row naming its own value says a detached address stands alone.

Membership is resolved at read (`mash_storage::projects::Aliases`): an
identifier is its own project until a row says otherwise, rows are followed
to the end (at most 16 hops) and a circle resolves to its least key, so the
answer depends on the rows alone, not their order (property-tested).
`history/projects/reads.rs::scoped` turns a requested repository or folder
scope into the stored scopes it covers: every stored repository scope, from
any machine, whose key resolves to the same project, and the caller's own
folder scopes in it. Recall (both formats), `list_records` with a scope and
moves use it; `stamp` names each returned record's project beside its
unchanged `scope` (also `get_record` and the queue). Record evidence checks
compare repository scopes by key, so a citation in a chat whose `origin`
is spelled differently still counts.

The service writes an alias by itself only for a rename
(`aliases::renames`): the addresses seen in one folder on one machine,
newest last, join the newest while each step back kept the repository's
name or its owner; the first step that kept neither ends it. It looks after
each chat write (`ChatWrite::finish`), once at service start for stored chats
(`detect_renames`), and when a client reports its checkout
(`/v1/projects/observe`, from `mash status` and any recall whose scope names
the checkout the process runs in; the session-start hook starts `mash mcp`
in the project's folder for this). Detected rows are `INSERT … ON CONFLICT DO
NOTHING`, so a person's row is never overwritten. A linked worktree reports
its main checkout (`git rev-parse --git-common-dir`) as its folder; its
`origin` is the main checkout's. Forgetting a chat or record removes
detected repository aliases whose address no retained chat or record names
(`projects::prune`); confirmed rows stay until detached.

`/v1/projects/change` (`join`, `detach`, `describe`) writes one row under the
caller's machine lock and announces a change to every machine's lists.
`mash doctor` reads `/v1/projects`' `cases` (a folder whose chats ran under
addresses that are not one project, with the records saved under the
earlier ones) and the projects that are folders of this machine that no
longer exist, and names the `projects` tool call for each.

`/v1/records/move` previews or carries out a move (`records/moving.rs`). The
preview is a read-only repeatable-read transaction; its `revision` is a
BLAKE3 hash of the target and each selected `(node, id, revision)`. The
confirm reads the selection, takes the record locks of the caller's and every
selected owner's machine in machine order (as forgets do), reads it again and refuses
with a conflict unless it hashes to the confirmed revision. Each record
gains revision N+1 copying N's body, `recorded_at`, search key, evidence,
confirmations and reviews, with `moved_from` = N's scope; reviews naming it
as the other record of a pair move to N+1, so a settled pair stays settled.
Each owner's `record_revision` is bumped. A move writes under the owners'
locks within one transaction and adds no ordering between separate durable
writes, so no protocol model changes. Portable archives carry `moved_from`
on a revision row, and (format 2) the project rows that name addresses and the
archived machine's folders.

### Chats by project

Branch 2. A chat's project is its repository address key; a chat without one
belongs to its main checkout's folder, else its own folder, on its machine
(`projects::chats::of_chat`), followed through the aliases like a record's
scope. Indexing records the main checkout (`platform::checkout::main_folder`,
`git rev-parse --show-toplevel --git-common-dir`, cached per folder) as the
ingestion chat's optional `main_project`, sent with protocol 2 and kept in
schema 34's `mash.chats.main_project`. Like `ssh_copy` it is written beside the
canonical `ChatRecord`, not in it, so no chat fingerprint or search view
depends on it; a chat indexed before schema 34 gains it when its source next
changes.

No resolved project is stored on a chat. The service resolves it whenever it
answers (`projects::chats::Resolver`, built from the group's aliases and
names once per answer): catalogue and `list_chats` rows and search hits carry
`project_key` and `project_name` (left out for protocol 1 clients, which
refuse unknown catalogue fields: `window::fit_chats`). A project filter value
(`list_chats` `project`, search `project`) is an address in any spelling, a
`machine:/folder` label or a name (ASCII case-insensitive, against the given
name or the repository's or folder's); an absolute folder keeps the earlier
exact-folder meaning. `list_chats` filters the stamped rows. Search sends a
non-folder value as the filter `in_project`, and the service replaces it
before searching (`projects::chats::expand`) with conditions over what each
chat recorded: any of the project's stored repository addresses (raw
spellings), or, per machine, one of its folders with none of the addresses
that resolve elsewhere. The search index stays as published: an alias change
needs no payload update, vector or freshness change, and a stored-places read
(`SELECT DISTINCT node_id,project,main_project,repository`) costs one query per
filtered search. A project known by more places than fit the filter limits is
refused with a usage error. A property test checks that the expanded filter
selects exactly the chats the listing's selector selects.

### Project resolution in analytics

Schema 35 adds `mash.project_lookup`, a derived mapping from each raw place
to the masked key and name produced by that same Rust resolver. Repository
rows include their machine for deletion and scope; repositories still resolve
to group-wide keys. Folder keys include their machine. SHA-256 indexes of the
raw value and encoded scope permit long folder names. View joins use these
unique keys and compare the bytes too, so PostgreSQL can omit the lookup
when a query does not use project resolution. A plan test checks that. The
restricted reader can read only the analytical views, never the lookup's raw
values. `chats`, `memory_records` and `memory_misses` append `project_key` and
`project_name`; the builder offers both as dimensions. Analytical source and
catalogue rows omit these fields for protocol 1 clients.

Every relevant write maintains the lookup in its transaction. Ordinary chat
ingestion reads only that chat's missing places, and usage reads only its
batch; aliases, names, records, moves, forgets and imports reconcile the
group's distinct places. Startup does the same for existing data and a new
`lookup::VERSION`. It is not exported and never invalidates search vectors.
After taking its machine and record locks, a writer takes the group advisory
lock before reading or changing aliases, then keeps it through commit.
Reconciliation never takes machine or record locks. A source commit takes it
when it has written the chat, as its last step but the receipt, so a record
write elsewhere in the group waits for no more than that. Machine deletion removes that machine's lookup
rows by trigger; retirement also prunes aliases and reconciles the group.
Usage recording takes its group locks in order before inserting. Usage
cleanup selects bounded candidate IDs without locking rows, then takes
their group locks in order before deleting. This keeps its row locks in the
same order as retirement's cascade; clearing a group's log does the same.
`protocol/ProjectLookup.tla` checks the transaction ordering and rollback.

Your month's chat and memory fingerprints include the resolved keys and
names of its selected rows. A project change makes those months stale, not
months that contain no affected rows. `messages` and `message_analytics`
also append `context_parent`: null is implicit linear continuation, the empty
string is a recorded root, otherwise it is the parent's stable message ID in that source and
chat. Semantic turn membership is unchanged; see the ancestry and turn
guidance in [Insights](../insights.md).

## Needs-you queue

`POST /v1/records/queue` (`records::queue`, store
`history/records/queue.rs`) is a read across the group's machines. Nothing
writes it: a record leaves when its owner changes it or the person
[reviews](#reviews) it, and every test below reads the record as its reviews
make it read. Each queued record carries `actions`: the reviews the service
takes of it for that item without a citation (`holds` and `both_hold` for a
conflict; `keep`, when the record cites the person's own message, and
`withdraw` for a candidate; `withdraw` for a changed source; `still_holds`
and `withdraw` for an unasked record).

- **Reasons, in order.** `conflict` is each `contradicts` link whose two
  records are established and current (the predicate of `conflicted`), one
  item per link. `may_conflict` is a pair suggested by
  [possible conflicts](#possible-conflicts), each record in one pair at most
  (its next pair comes up once that one is settled), `since` being the later
  of the two saves. `unconfirmed` is a candidate that has not ended.
  `source_changed` is an established record that has not ended and whose
  `evidence_current` is false, as `get_record` computes it. A record is queued
  once, under the first reason that applies; newest first within a reason.
- **`unasked_90_days`** is an established record in force whose current
  revision is at least 90 days old, that has no confirmation or review of
  that revision since and that no agent asked for in those 90 days (`unasked` in `queue.rs`). Asked is the
  read signal's rule (`reads.rs`, the `memory_reads` view): an answered
  `recall_records`, `list_records` or `get_record` naming the record, from
  any machine of the group, other than a hook's injection, the dashboard's
  own reads and reads from a forgotten chat. The queue itself is not logged,
  so reading it never takes a record out. The usage log must cover the
  window: when the group has no event, or its earliest is less than 89 days
  old (the log is off, was cleared, began recently, or `[usage]
  retention_days` is under 90), the queue gives none rather than guess. The
  day of slack is for the hourly pruning, which at the default 90-day
  retention leaves the first event just inside the window.
- **Bounds.** At most 256 links, 256 established records in force for
  possible conflicts, 256 candidate or suspect records and 256 unasked
  records are examined (`scan_limited` says when more exist) and 50 items
  returned;
  `total` counts all that were examined. `count_only` answers without records.
- **`queue_revision`** is the blake3 of the sorted items, each its reason and
  its records' `(node, id, revision)`. It changes when an item joins or leaves
  or a queued record gains a revision.
- **Masking and the usage log.** Records are masked with `responses()` like
  every record answer. The read is not a usage event: the queue offered the
  records, nobody asked for them, and counting it would mark every queued
  record as asked for.
- **Clients.** MCP `list_records` with `needs_review: true`
  (`mash-mcp/src/listing.rs`) and the dashboard's `GET /api/records/queue`
  (`?count=true` for the count) both run `Operation::RecordQueue`. The
  dashboard's answer adds `reviewable`: whether it takes a review.

## Read signal on a record

`get_record` and `list_records` with `reads: true` answer `reads` on each
record (`records::Reads`, counted in `history/records/reads.rs`). Beside the
counts it carries what tells no reads from no log, both additions to a lenient
answer type that older clients ignore:

- `since`: the group's oldest usage event of any kind, in milliseconds, set by
  the store with the counts; absent when the log holds nothing for the group.
- `recording`: whether this service keeps the log (`[usage] record`), set by
  `mash-server` (`usage::Recorder::mark`) on the way out, since the store does
  not know the setting; absent from a service that predates it.

The dashboard's `/api/record` always asks for `reads`, and `/api/records`
takes `reads=true`; both are the dashboard's own reads, which the log records
as such and the asked count leaves out.

## Possible conflicts

Two current records about the same subject that may say different things
(`history/records/likeness.rs` decides, `suggestions.rs` reads). Mash only
suggests them: it never writes a `contradicts` link, never picks a side, and
calls no model.

- **The rule.** Each statement's words are the A-weight lexemes of its
  full-text key (`tsvector_to_array(ts_filter(search_text,'{a}'))`, schema
  29's masked statement through the `simple` configuration). Subject words are
  those words minus a fixed list of short function words and of negations
  ("not", "never", "no", "don" from "don't", "avoid", "without" and the other
  contracted negatives). A pair may conflict when they share at least two
  subject words and at least 60% of the subject words either has (`THRESHOLD`),
  their word sets differ, and either exactly one has a negation or each has a
  subject word the other lacks. The same words in another order, or one
  statement that only adds words to the other, are a restatement: the
  duplicate check's (`find_record_matches`), not a conflict. At 60% a single
  changed word is flagged once three subject words are shared, and a rewording
  that changes several words at once is not: the made-up pairs in
  `likeness_tests.rs` (contradicting, agreeing in other words, elaborating,
  unrelated) fix where the line falls. Synonyms ("runs" and "listens") look
  like a changed value and are flagged; "Both hold" settles them once.
- **Same subject, same place.** Both records have one kind and one place
  (`suggestions::place`), on any machine of the group. A repository or folder
  scope's place is its project, resolved through `project_aliases` as recall
  and the queue resolve it, so a renamed repository's old and new addresses,
  and a folder joined to the project, are one place. A personal record's
  place is the person's on every machine; a chat's is that chat on its
  machine. At save the group's distinct stored scopes of the record's kind
  (tens) are keyed in Rust and the candidates read by `(node_id, scope)`.
- **At save.** `create`, `revise`, `supersede` and `extract_records` answer
  each receipt with `may_conflict` (`records::matches::MayConflict`, at most
  three, closest first) inside the saving transaction, after the receipt is
  stored, so `record_operations` never holds another record's words and a
  replay answers with what may conflict then. The saved record must be in
  force (any review); candidates are records of its kind and scope in force on
  any machine, found by a GIN probe of the key for any of its subject words,
  the 256 newest of those compared. The field is on the lenient `Receipt`, so
  no protocol raise.
- **In the queue.** The 256 newest established records in force group-wide
  are read once with their words, bucketed by kind and scope, and compared
  pairwise in memory: at most 32,640 comparisons of small sets, no stored
  pair and no per-record query. A pair is left out while either record has a
  `both_hold` naming the other at both current revisions. Older records
  beyond the scan are not compared (`scan_limited`).
- **Settling.** `holds` and `both_hold` take a may-conflict pair as they
  take a linked one: `review.rs::pair` accepts two records linked as
  contradicting on one machine or a pair `suggestions::suggested` still
  qualifies, both established and in force at the stated revisions.

## Reviews

A review is the person's decision about one revision of one record
(`records::review`, store `history/records/review.rs`, table
`mash.record_reviews`, schema 31; schema 33 adds `related_node`). Any machine of the group may write one,
for a record any of them owns: the person owns every machine, and the
dashboard and an agent on the laptop must be able to settle a record the
desktop saved. Ownership does not change. Only the owner writes revisions;
a review is stored beside the record under the owner's `node_id`, with
`reviewer_node` naming the machine whose credential wrote it.

- **Effect.** A review applies only while the revision it names is the
  record's current one, so the owner's next revision ends it and there is
  nothing to reconcile. `keep` makes a candidate read as established;
  `withdraw` makes the record read as withdrawn, `valid_until` being the
  review's time; `holds` settles a `contradicts` or may-conflict pair for
  the reviewed record and writes a `withdraw` for the other in the same
  transaction, under the other record's own machine, with `related_node`
  naming the first record's machine when it differs;
  `both_hold` writes a row on each record of the pair, after which the pair
  is neither `conflicted` nor queued until either gains a revision;
  `still_holds` changes nothing but the 90-day clock. `reading::read`
  applies `keep` and `withdraw` to the current revision's body and lists the
  reviews as the record's `reviews`; `reading::stored` is the owner's own
  words, which the owner's changes start from. SQL that filters on state or
  review (`listing.rs`, `queue.rs`, `conflicted`) reads
  `mash.effective_body(revision)`, the same overlay on the masked body.
- **What each needs.** `keep`: a candidate, not ended, with current
  evidence. `withdraw`: a record not already superseded or withdrawn.
  `still_holds`: established and in force. `holds` and `both_hold`: two
  different records, linked as contradicting on one machine or a pair that
  [may conflict](#possible-conflicts) on any, both established and in force,
  each at the stated revision; `related.node_id` names the other record's
  machine when it is not the reviewed record's.
- **Evidence.** `via` is `agent` or `dashboard`. An agent's review cites
  exactly one message: the person's own (`origin = person`, user role), in a
  chat on the reviewing machine, checked by `evidence::verify` as an
  endorsement without the record's scope. The dashboard's cites nothing: it
  is the signed-in person's click, attribution of the same standing as
  `recorded_by`, not proof. So a dashboard `keep` is taken only when the
  candidate's revision already cites a message the person typed; any other
  candidate is kept through an agent. Forgetting the cited chat deletes the
  review (`forget.rs`) and the record reads as before it.
- **Transaction.** `POST /v1/records/review` runs through `mutations::run`
  like every canonical write. The transaction takes the owner's record lock
  (the one the owner's own mutations and forgets take; see
  [Record locks](#record-locks)), for a pair on two machines both owners'
  locks, and for an agent's review also the reviewer's, whose chat its
  evidence is in, all in machine order. It answers a
  repeated `operation_id` from `record_operations` (under the owner's node;
  a different request with the same ID is a conflict), checks the stated
  revision, writes the rows and the receipt and increments each owner's
  `record_revision`, then commits. Forgetting a record deletes the reviews
  that name it on any machine (`mutation::purge`) and increments the
  `record_revision` of each other machine it deleted one from. It first takes
  the record locks of its own machine and of those machines in machine order
  (`HistoryStore::forgetting` for a record, `forget.rs::lock_records` for a
  chat's records, both through `locks::lock_records`), so it waits for a
  review of the same pair rather than deadlocking with it. The machines are
  read before the locks; a review naming the record written in between held
  the record's record lock, so the set is read again once that lock is held
  and the forget starts over, at most four times, if it grew; `purge`
  refuses to run without them. A stale revision is refused with a
  conflict. Forgetting a chat that reviews made on this machine cite
  (`forget.rs`) moves the record revision of each machine owning a reviewed
  record; it takes its own machine lock, then the record locks of those
  machines and its own in machine order, before it changes anything, and starts over when a review citing the chat appears
  for a machine it had not locked. The protocol model is `protocol/Records.tla`.
- **Agents.** `record` with `action: "review"` (`Change::Review`) is sent to
  `/v1/records/mutate`, which hands it to the same transaction with
  `via = agent`; `node_id` names the owner when it is not the caller.
- **Dashboard.** `POST /api/records/review` (`mash-dash/src/review.rs`) is
  the one history route that is not a read. It is in `access::takes_post`,
  so a request with an `Origin` must match its `Host`; it needs sign-in like
  every `/api` route; and it answers 403 unless the dashboard is on loopback
  or was started with a services configuration, the rule for settings
  changes. The body is `{operation_id, record, action, related,
  queue_revision}` and nothing else: `via` is set to `dashboard` on the
  server and unknown fields are refused. The handler compares
  `queue_revision` with the queue as it is (409 when the page is out of
  date), then runs `Operation::RecordReview` with the machine credential;
  the service checks the record's revision in its transaction and a conflict
  comes back as 409. The browser makes one `operation_id` a click and
  reuses it when the reader presses again after an unknown outcome; neither
  it nor the dashboard sends a review twice by itself. The page rereads the
  queue after a review instead of guessing what it changed.
- **Forgetting and archives.** A record's reviews cascade from its
  revisions; `mutation::purge` also deletes reviews naming it as the other
  record. An archive carries a machine's reviews of its own records, with
  the reviewer left out when it is that machine, so a restore makes them the
  restoring machine's.
- **Analytics.** `memory_reviews` has a row per review with `applies`;
  `memory_records` appends `review_action`, `reviewed_at`, `effective_state`
  and `effective_review`. Its `state`, `review` and `conflicted`, and
  `memory_events`, stay what the owner wrote, as released views keep their
  columns' meaning. Your month reads the effective columns
  (`analytics/reflection_memory.sql`): a record withdrawn by review counts as
  withdrawn in the period of the review, and because the rows feed the
  month's memory fingerprint, a `keep` or `withdraw` marks the months the
  record is counted in as out of date like any other record change.

## Read limits and paging

Detail kept out of the user guide (`docs/records.md`):

- Recall ranks established current records first, with bounded boosts for
  distinct confirmations and recent recording dates. It scans at most 256
  records in the scope: the most recent ones without a query, as
  `find_record_matches` does, and with a query the best ranked of those
  holding any of its words, so an old record that answers the query is not
  cut off by newer ones that do not.
- Ranking is PostgreSQL's built-in full-text search over
  `record_revisions.search_text` (schema 29, GIN index
  `record_revisions_search`), never Qdrant: records are canonical rows, and
  chat search still covers dialogue only. The key is a function of stored
  masked display text alone (`records/search_text.rs`): `display_body`'s
  statement at weight A, its rationale at B and the revision's
  `display_quote`s (first 100,000 characters) at C, in the `simple`
  configuration, which neither stems nor guesses a language, after ASCII
  punctuation becomes spaces so a path or identifier is found by its parts.
  A credential masked for display is therefore not matchable, whatever the
  service's response masking is set to. Every insert of a revision or of
  evidence renews the key in the same transaction; schema 29's migration
  filled earlier rows with the same expression, and a test compares the two.
  A forgotten record's revisions are deleted, and the key with them.
- A query is its runs of letters and digits, at most sixteen, each once. A
  word of four characters or more is a prefix term (`deploy:*`), which stands
  in for stemming. Recall matches any word and the ranked list every word.
  The score is `ts_rank_cd(…, 32)` raised by at most a tenth for a recent
  revision in recall's 7, 30 and 90 day steps; recall reports it in
  thousandths plus the confirmation boost. `matched` on a recall item or a
  ranked list record names the fields holding any of the words, read per
  weight with `ts_filter`.
- `list_records` with `ranked: true` and a `query` orders in-force
  established records first, then by score; conflicted and stale records
  keep their place and are labelled by the reader. Without `ranked` a query
  remains the exact phrase in the statement, newest first, which the CLI and
  Raycast rely on. `chats` (at most 50) lists records citing any of the
  named chats in any retained revision, as `chat` does for one; the dashboard
  uses it once per page of search results for "Saved as".
- Recall reads every machine in the group for repository and personal scopes
  (`machines: group`, the default, which older clients get by sending nothing)
  and only the caller's machine for local-project and chat scopes, or with
  `machines: this`. The caller's records come first in the scan and in each
  status band, then other machines' by score. Records of the same kind with
  the same lowercased statement (`statement_lower`) collapse into the
  best-ranked one, whose `node_id` names its machine and `also_on` the others;
  differing statements are never merged. The candidate scan, result limit and
  byte budget apply after the collapse as before. There is no owner
  predicate: `record_owner` is a random token per machine, so filtering on it
  would make personal recall this machine's again; a group is one person's.
- Each item carries `valid_from` (its `effective_at`, else its earliest cited
  message), `valid_until` for a superseded or withdrawn record (the live
  successor's `effective_at`, else its first `recorded_at`; without one, the
  first revision after the record last held), and `agent`, the provider of
  the chat holding revision 1's first endorsement, else its first evidence.
  They are derived in recall's read transaction (`records/validity.rs`), never
  stored. A superseded or withdrawn candidate is inactive, not a candidate.
- `get_record` and `list_records` carry the same three fields on each record,
  from the same functions (`validity::stamp`), for the record's current
  revision. `list_records` takes `as_of` (Unix ms) and keeps records whose
  span contains it: `valid_from <= as_of < valid_until`, an absent end being
  open and an unknown start never matching (`validity::held`). With `as_of`
  the default listing admits superseded and withdrawn records as well as
  current ones, still established and with current evidence;
  `include_inactive` drops those two conditions as usual. The span is that of
  the current revision, so a record revised in place is listed with today's
  statement and `effective_at`. Both filters run after the SQL page is read,
  so a page can be short, as with the default listing. `agent` filters in SQL
  on the same chat `validity::agent` reads.
- `format: index` (`records/recall_index.rs`) is recall without a query, for
  the start of a session. It scans the same 256 records, ordered by scope
  (the requested one before personal), then `recorded_at` descending, then
  the caller's machine, and lists only established records in force with
  current evidence and no conflict; candidates, stale and conflicted records
  are counted in `needs_review`, ended and not-yet-effective ones dropped.
  Statements collapse across machines as in ranked recall, except that the
  caller's copy stands in the place of another machine's. The survivors are
  then ordered by `recall::index::Standing::arrange`: scope first; then
  agents' asked reads in the last 90 days (`reads::asked`, the read signal's
  one rule bounded by time), most first, then the latest; then the person's
  latest confirmation or non-withdrawing review of the current revision in
  that time; then `recorded_at`, the scan order breaking ties. The scan's
  256 are the newest, so a record older than those cannot rise by being read.
  The budget keeps a prefix of that order (`Index::admit`): the first line
  that would pass `limit` or `byte_budget` ends the list, and it and
  everything after it count as `omitted`. The lines kept are then grouped by
  kind (`Index::arrange`), order kept within each group. Bytes are those of
  `recall::index::render`, the form the hooks render: each group's heading
  (`Decisions:`, `Preferences:`, `Notes:`, `Decisions the agent made
  itself:`) before its first line, and `- [KEY] "statement" (saved on NODE)`,
  the statement a JSON string cut to 80 characters, plus a line break each.
  `KEY` is the first 12 hex digits of the ID's digest (`record/OWNER/DIGEST`)
  and the whole ID for an ID of another form. `get_record` takes a key,
  12 to 64 lowercase hex digits, as `id` and reads the one live record on the
  named machine whose digest starts with it (`records.rs::by_key`); a key no
  record has reads as an unknown ID, one several have is refused. On the
  person's installation in December 2026 the IDs were 104 bytes of a
  260-byte line, so the old 3,072-byte index showed 11 of the project's 44
  records; keys, 80 characters, headings instead of labels and no date fit
  about 39 in 4,096 bytes. `mash status` (CLI and
  MCP) asks for the default index of the checkout it runs in, repository
  scope by its `origin` address as the hooks name it, else the local project,
  and reports `memory`; the dashboard's status asks for none.
  In the usage log the hook's index is what a session was shown (`injected`
  in a record's `reads`, `session_start` in `memory_reads`). Any other index,
  `mash status` included, lists records nobody asked for: `recall` in
  `mash-server`'s `memory.rs` records the event without a count or the
  records it listed, so it is not an asked read of them, cannot keep a
  record out of the queue's `unasked_90_days`, and is not a miss.
- File recall matches the exact relative path in record text or retained
  quotes: `src/main.rs` does not match `other/src/main.rs` or
  `src/main.rs.bak`. Personal scope expansion is disabled for file requests.
- Plugin hooks call the same service recall API with a short deadline and
  continue without record context if it fails; at session start they add one
  line naming the failure and `/mash:status`. They label a record whose
  `node_id` is neither the response's `local_node` nor shares its statement
  with this machine "(saved on NODE)", and pass that `node_id` to `get_record`.
  The session-start hook asks for the index and renders its lines itself,
  under a header that frames them as saved data, re-applying the line, byte
  and statement caps whatever the service returned and grouping by kind the
  same way (an earlier service's lines come newest first and ungrouped); an
  index with a line whose ID, key or machine could break that framing is not
  shown. A line without a `key`, from an earlier service, shows its whole ID. For such an
  index, and from a Mash that refuses `format`, the hook asks for the earlier
  three-record hint instead. The index is injected
  at session start only. The safety-net reminder rides
  on the next prompt; the agent never takes a turn only to report that there
  was nothing to save.
- `get_record` history returns up to eight revisions per page, newest first
  (`limit` 1 to 20 with `history: true`). `next_before_revision` is passed back
  as `before_revision`; new revisions do not shift that cursor. Links are paged
  separately in 128s: `next_link_offset` is passed back as `link_offset`.
- `reads: true` on `get_record` or `list_records` adds each record's `reads`
  (`asked`, `injected`, `last_asked_at`, `last_injected_at`, `agents`), counted
  from the service's usage log across the group. It is the per-record form of
  the `memory_reads` view (schema 30) and follows it: a read by a client named
  `mash-…-hook` is injected, a read from a forgotten chat is not counted, and
  `asked` also leaves out the dashboard and desktop app. Reading never
  changes a record or its `record_revision`. The field sits on the lenient
  `Record`, so an older client ignores it, and a client only sends `reads`
  when it is true.
- `recalled_in: {chat, node_id}` on `list_records` lists the records a chat's
  agent read: an answered recall, list or lookup whose `caller_session` is
  the chat's ID or its `source_session`, on the chat's machine (the caller's
  when `node_id` is absent), and which `memory_reads` would tell against that
  chat (the chat with that ID, else the first with that session). Records may
  be on any machine. The dashboard's own reads are none of a chat's, and a
  forgotten chat or record lists nothing. With `reads`, the counts are that
  chat's: `injected` is "given at the start" (session start or file hint) and
  `asked` is the agent's own reads. One SQL condition
  (`records/reads.rs::in_chat`) serves the filter and the counts; it must keep
  the same asked/injected rule as `memory_reads`, `reads.rs` and `queue.rs`.
  The service logs such a list with the chat as a named reference, so
  forgetting the chat removes it. The dashboard's chat page reads it as
  **Recalled in this chat**.
- Link and list offsets describe current data; a traversal restarts if
  concurrent edits change relationships or list order. Pages also have size
  limits, so a short page is not necessarily the last.
  Shared list pages visit nodes in order and can be empty when a node's
  records are inactive.
- Each revision's `confirmation_history` lists distinct supporting message IDs
  with the dates the confirmations were recorded. A correction starts a new
  revision with its own confirmations; earlier history stays with the earlier
  interpretation.
- An exact duplicate requires all interpretation fields to agree, including
  state, review and effective time, but ignores which agent recorded it.
  Reuse leaves the original attribution unchanged.
- Retained evidence stores its stated purpose and the source message's role at
  recording time. Older records without these fields show them as unknown;
  Mash does not guess whether an old quote was an endorsement.
  A changed or unknown source role makes the evidence stale even when the
  quoted text still matches; such records are reviewed with `include_inactive`
  and revised with verified sources.
- Links describe record identities, not current wording. Adding or retrying a
  link never adds confirmations. Links made from schema 28 on store
  `linked_at`, the mutation's time; earlier ones have none, and portable
  archives do not carry it.
- Attribution is derived, not stored: the analytical views give a record's
  `agent` as the provider of the chat holding revision 1's first endorsement,
  else its first evidence, and its `machine` as the owning node. `recorded_by`
  stays the caller's display text and is never parsed, so the typed body (and
  exact-duplicate matching) does not change. Forgetting a chat purges every
  record citing it, so the attributed chat is never a forgotten one.
- Backfill skips completed source versions through extraction checkpoints;
  changed sources become eligible again and nothing is delegated to later
  conversations.

## Acceptance evidence

Required tests cover supported record kinds and illegal states; scope/owner rejection;
quotes, stale evidence and short approval context; confirmation replay; competing
supersessions; correction versus changed choice; A to B to A; forget across all
revisions; record-only service mutations; portable archives;
migration rollback and retained identities; stale runtime rejection; file recall
bounds and private spans. A bounded protocol model covers receipt atomicity,
competing revisions and publication of deletion, with source mappings and explicit
failure boundaries. Passing storage-only tests does not certify the whole feature.
