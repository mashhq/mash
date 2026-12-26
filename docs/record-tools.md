# MCP tools for saved memory

Use this reference when calling Ragabond's tools directly. For saving and reviewing
memory in a connected agent or the dashboard, see [Use Ragabond memory](records.md).
For the current arguments for each tool, see [the MCP tool reference](tools.md#save-and-recall-records)
or ask a connected client to call `help` with `topic: "records"`.

## Recall records

Ask your agent to call `recall_records` with an exact `scope`:

```json
{"scope": {"kind": "repository", "identity": "YOUR_REPOSITORY_ID"}, "query": "search engine"}
```

The optional `query` ranks records by matching words and needs no embedding
model. Established current records come first, then candidates with
`status: "candidate"`.

- Recall returns at most eight records and 6,000 bytes by default. Adjust with
  `limit` (1–20) and `byte_budget` (1,024–32,768).
- `truncated` means a relevant result did not fit. `scan_limited` means the
  scope held more than 256 recent records. Use `list_records` for a complete
  inspection.
- `include_review` adds records labeled `stale_evidence` or `inactive`, and
  records with `conflicted: true`. Default recall and the plugin hooks omit
  them. These labels are not approval.
- `include_personal` adds personal records alongside another scope.
- `file: "src/main.rs"` with a repository or local-project scope matches that
  exact relative path in the record text or quotes.

### The session index

`format: "index"` returns what a session starts with instead of whole records:

```json
{"scope": {"kind": "repository", "identity": "YOUR_REPOSITORY_ID"}, "format": "index", "include_personal": true}
```

- `index.lines` holds one line for each established record in force: `id`,
  `key` (the first 12 hex digits of the ID's digest, which `get_record` takes
  as `id`), `kind`, `statement` (flattened to one line of at most 80
  characters), `valid_from`, `node_id` when another machine saved it, and
  `agent_decided` for a decision the agent made itself. Candidates, stale,
  inactive and conflicted records are never listed; `index.needs_review`
  counts those awaiting review.
- The scope's records come before personal ones. Within each, records agents
  asked for in the last 90 days come first, most asked first (the asked count
  of a record's `reads`, limited to that window), then those the person
  confirmed or reviewed in that time, latest first, then the newest. A
  statement several machines saved is listed once, as this machine's when it
  holds one. The lines that fit are then grouped by kind: decisions,
  preferences, notes, then decisions the agent made itself, each in that
  order.
- `limit` is the most lines (1–60, 50 by default) and `byte_budget` the most
  bytes of them as shown to an agent, with a heading for each kind
  (1,024–8,192, 4,096 by default). `index.bytes` is what the lines use,
  `index.budget` the budget, and `index.omitted` the records left out, which
  a `recall_records` query or `list_records` reaches.
- It takes no `query`, `file` or `include_review`.
- Listing the index is not asking for the records on it: it adds nothing to
  a record's `reads`.

## Inspect existing records

Call `list_records`. By default it returns established
current records whose evidence still matches the saved messages. Each one is
its current statement, reason, scope and the messages it cites; pass
`detail: "extended"` for quotes, confirmations, the owner and links.

- `include_inactive` adds candidates, older choices and records with changed
  or missing sources.
- `kind`, `state` and `review` filter on the latest revision. `chat` selects
  records citing that chat in any retained revision. `agent` selects records
  whose first supporting chat was with that agent, such as `codex`.
- Each record has `valid_from`, since when its statement holds: its
  `effective_at`, or else the time of its earliest cited message. A record
  that was replaced or withdrawn also has `valid_until`.
- `as_of` (Unix milliseconds) lists what held at that time: records whose
  `valid_from` is at or before it and whose `valid_until` is later or absent.
  Records replaced or withdrawn since are included, with the statement they
  have now. Records whose start is unknown are left out. Add
  `include_inactive` to see candidates and proposals from that time too.
- Follow `next_offset` to continue, keeping the filters unchanged. A page can
  be short or hold no current records without being the last one.

- `needs_review: true` returns instead the records that
  [need the person](records.md#what-needs-you), across every machine in the
  group: up to 50 `items`, each with a `reason` (`conflict`, `may_conflict`,
  `unconfirmed`, `source_changed`, `unasked_90_days`), the records it concerns
  and `since`. A `may_conflict` item is two established records in force,
  possibly saved on different machines, that
  [may conflict](#possible-conflicts). `total` counts every item and `queue_revision` changes when
  the queue does. Pass it with `detail` alone. Settle an item with a
  [review](#review-a-record-on-any-machine) or an edit.

Call `get_record` with a returned ID to read one record and its evidence. Set
`history` to `true` for prior revisions, confirmations and links to
replacement records, following the returned cursors until they are null.
Confirmation dates are when each confirmation was recorded, not when the
original message was sent.

To see whether a record is being used, pass `reads: true` to either tool. Each
record then carries `reads`: `asked`, how many times an agent or a command
asked for it (a recall, a list or a lookup) and `last_asked_at`; `injected`,
how many times Ragabond's plugin showed it to an agent unasked, at the start of a
session or beside a file, and `last_injected_at`; and `agents`, who asked.
Zeros mean nobody read it. The counts cover every machine in the group, leave
out the dashboard's own lists, and come from the service's
[usage log](privacy.md#the-usage-log), so they reach back as far as it does
(90 days by default) and stay at zero when the log is off.

### Records across machines

`list_records` reads authorized service history. Results
include `node_id`, and `owner` with `detail: "extended"`; identical statements
from different owners stay separate. Select one node with `node_id`, and pass `next_cursor` back as
`cursor` with the same filters until no cursor remains. Pass a result's
`node_id` alongside its `id` to `get_record` to select the owning machine.

Reads and edits use your configured group's authentication and need no models.
The service persists mutations transactionally for the authenticated owner.
A project-path scope describes where a record applies within that history.

## Save a conclusion

Read the supporting chat first, then call the `record` MCP
tool with an operation ID and an action. Every field sits at the top level:

```json
{
  "operation_id": "choose-service-qdrant-1",
  "action": "create",
  "scope": {"kind": "chat", "id": "RETURNED_CHAT_ID"},
  "kind": "decision",
  "state": "accepted",
  "statement": "Use Qdrant for service search.",
  "recorded_by": "My coding agent",
  "review": "established",
  "evidence": [{
    "message_id": "RETURNED_USER_MESSAGE_ID",
    "quote": "Yes, let's use Qdrant.",
    "purpose": "endorsement"
  }]
}
```

Replace the IDs and the quote with actual evidence. Reuse the same operation
ID only when retrying the same request after a lost response.

**Scope** is one of:

- `personal`, within this record owner's namespace
- `repository` with an exact `identity`
- `local_project` with an absolute `path`
- `chat` with an `id`

Repository identity and project path must match the cited chat's metadata;
a matching project basename is not enough.

Pass **kind and state** at the top level of the tool call:

| Kind | States | Additional fields |
| --- | --- | --- |
| `decision` | `proposed`, `accepted`, `superseded`, `withdrawn` | optional alternatives and consequences |
| `preference` | `active`, `superseded`, `withdrawn` | optional conditions |
| `note` | `active`, `superseded`, `withdrawn` | none |

Optional `effective_at` uses Unix milliseconds; omit an unknown date. Choices
not yet in effect are left out of the default list.

Optional `icon` names what the record is about, from a fixed list. The
dashboard draws it beside the record; it changes nothing about how the record
is recalled or ranked. A name outside the list is refused, and the list only
grows, so a name that works today keeps working. `revise` and `supersede` take
it like any other field of the record: leave it out and the new revision has
none.

| Group | Icons |
| --- | --- |
| Data and storage | `database` (Database), `hard-drives` (Storage), `table` (Table), `cloud-arrow-up` (Upload), `archive` (Retention) |
| Security | `lock` (Access), `key` (Sign-in), `shield-check` (Protection) |
| Deploy and ops | `rocket` (Deploy), `git-branch` (Branch), `git-commit` (Commit), `terminal-window` (Command line), `bell` (Alert), `flag` (Feature flag), `arrows-clockwise` (Job or retry), `wrench` (Fix) |
| UI and design | `paint-brush` (Style), `layout` (Layout), `device-mobile` (Mobile), `chart-bar` (Chart), `sliders-horizontal` (Setting) |
| Testing | `test-tube` (Test), `bug` (Bug), `check-circle` (Check) |
| Performance | `lightning` (Speed), `gauge` (Limit), `heartbeat` (Reliability) |
| Search | `magnifying-glass` (Search), `funnel` (Filter) |
| Docs and writing | `book-open` (Docs), `pencil-simple` (Wording), `chat-text` (Reply style) |
| People and process | `users` (People), `handshake` (Agreement), `list-checks` (Plan), `question` (Open question) |
| Money | `credit-card` (Payment), `receipt` (Billing) |
| Time | `clock` (Time of day), `calendar-blank` (Date), `hourglass` (Expiry), `moon` (Late hours) |
| Misc | `globe` (Web), `plugs-connected` (API), `package` (Package), `code` (Code), `broom` (Cleanup), `envelope-simple` (Email), `dots-three-circle` (Other) |

`list_records`, `get_record`, `recall_records` and the queue return the `icon`
a record was saved with, and nothing for a record saved without one. Only the
dashboard fills the gap: it matches such a record's statement to the nearest
icon with the search model already installed on the computer running it,
without storing the match, and draws the kind's own icon when no model is
installed.

**Review** is `candidate` (the default) or `established`. Keep uncertain
interpretations as candidates. An established decision, preference or note
requires an `endorsement` citation of a message the person typed. A note is saved only when
the person asks for one, so it must be `established`. A decision with
`"decided_by": "agent"` instead requires a citation of the
agent's own message, and cannot revise or supersede a decision made by the
person. `recorded_by` is caller-supplied attribution, not authenticated
identity.

**Evidence** `purpose` is one of:

- `context` (the default): surrounding material, such as the proposal a short
  approval answers. Cite the proposal as `context` and the approval as
  `endorsement`.
- `endorsement`: the person visibly said it. Hook output, task notifications,
  other agents' messages, programs and scheduled prompts also appear on the
  person's side of a chat. Ragabond knows which messages those are, and a quote
  from one supports a record only as context: it cannot make the record
  established.
- `report`: a source's attributed factual claim. It does not assert the
  person's approval.

An agent recording from its own running session can cite it without a message
ID. Ragabond cites the latest message in that session containing the quote:

```json
{"session_id": "THE_AGENTS_SESSION_ID", "quote": "Yes, let's use Qdrant.", "purpose": "endorsement"}
```

The session's message must be in history. When it is not yet, Ragabond indexes
that session first: only the history files that hold it, found by the
session's ID, and of a database that keeps an agent's sessions together
(OpenCode, Cursor, Antigravity, Codex's session store) only that session
(every history, when none is named after it). When another
process already indexes, such as `mash index --watch`, Ragabond sends the change
again while that process publishes the session. Either way it waits at most
40 seconds, reporting progress to a client that asked for it, then answers a
retryable error that says why. Indexing a long session can take longer,
especially after an upgrade that reads history again; it goes on after the
answer, so try again a minute later, or cite the message by `message_id`.
A save whose message is already in history does not wait for indexing, even
of a very large session on the same computer: memory has a lock of its own.

A quote must be the message's own words. Line breaks and runs of spaces may
differ, so a quote may join two lines with one space; letters, case and
punctuation may not. The record keeps the message's own text of the quote.
A quote that is not found is refused with the number of the evidence item,
counted from 1, and the reason.

Record writes reject text containing private spans. They also reject a
statement, rationale, `recorded_by` or detail that contains a credential Ragabond
recognizes, or a chat-template token such as `<|im_start|>`, `[INST]`, `</s>`,
`<system>` or a `Human:` or `Assistant:` label at the start of a line: describe
the credential without its value. Quotes are not checked, because they must
match the message; normal output applies your configured credential
masking to them.

### Check for duplicates

Before creating a record, call `find_record_matches` with the proposed `scope`
and `body`. It returns up to eight exact or similar-wording suggestions of the
same kind and scope from every machine in the group, this machine's first, each
with the `node_id` that saved it. Similar wording does not prove agreement, and
suggestions never merge records or add confirmations.

`create` reports an identical live record on this machine instead of adding a
second one. To reuse it, set `on_duplicate: "reuse"` on the create call; the
receipt then has `reused: true` and the existing record's ID and revision.
Reuse adds no evidence or confirmation and never revives a retired choice.

### Possible conflicts

The receipt of a `create`, `revise` or `supersede`, and each receipt of
`extract_records`, may carry `may_conflict`: up to three current records, on
any machine of the group, of the same kind and project, about the same subject
but not saying the same thing.

```json
{"record_id": "record/…/2c1f", "revision": 1, "related": null, "reused": false,
 "may_conflict": [{"node_id": "laptop", "id": "record/…/9a04", "revision": 1,
   "statement": "The dev API listens on port 8790", "saved_at": 1797033600000,
   "overlap_percent": 66,
   "note": "This may conflict with \"The dev API listens on port 8790\" (2026-12-12, laptop)."}]}
```

Ask the person which one holds. When the new record replaces the other on the
same machine, `supersede` it; otherwise [review](#review-a-record-on-any-machine)
the one that holds with `decision: "holds"`, or record that both hold with
`both_hold`. Never link the two as contradicting on a suggestion alone.

The match is by words, without a model. Two statements may conflict when at
least 60% of their subject words (every word but short function words and
negations) are shared, at least two of them, and either one negates what the
other does not ("never", "not", "don't", "avoid") or each has a word the other
lacks, such as "tabs" against "spaces". Statements with the same words, or one
that only adds words to the other, are restatements for the duplicate check
above. The same scope means the same project, on any machine: a renamed
repository's old and new addresses, or a folder joined to the project, count
as one. Personal records compare with personal ones, and a chat's with that
chat's.

## Correct or replace

Edits provide `expected: {"id": "RECORD_ID", "revision": 1}`. If another edit
has changed that revision, reread the record before trying again.

- `revise` corrects a summary or changes its lifecycle state, with supporting
  evidence. New revisions do not inherit confirmations of the old interpretation.
- `supersede` records a changed choice and retires its predecessor atomically.
  Returning to an earlier choice creates another record, preserving the sequence.
- `confirm` adds new supporting source messages to an established current record.
  Reusing the same evidence or retrying a request does not increase confirmations.
- `forget` removes the entire record, including its prior revisions and quotes.

To establish a candidate, `revise` it with a complete `body` that has
`review: "established"` and verified evidence. Reading or confirming a
candidate does not establish it.

### Review a record on any machine

Edits work only on the machine that saved the record. A review records the
person's decision about a record from any machine in the group, without
changing what was saved:

```json
{"operation_id": "review-1", "action": "review", "decision": "keep",
 "expected": {"id": "RECORD_ID", "revision": 1}, "node_id": "desktop",
 "evidence": [{"session_id": "SESSION_ID", "quote": "yes, three retries is right"}]}
```

- `decision` is `keep` (a candidate is what the person meant: it reads as
  established), `withdraw` (it no longer holds), `holds` (of two records
  linked as contradicting or that may conflict, this one holds and `target`
  reads as withdrawn), `both_hold` (this record and `target` do not conflict)
  or `still_holds` (it is not asked about again for 90 days).
- `node_id` is the record's machine, from the record; leave it out for this
  machine. `target` is the other record's `{id, revision}` for `holds` and
  `both_hold`, with its `node_id` when another machine holds it. Ragabond takes a
  pair linked as contradicting, or two established records in force that
  [may conflict](#possible-conflicts), and refuses any other.
- `evidence` is exactly one citation: the person's own reply deciding it, in
  your session.

The record then reads as decided everywhere, and lists its `reviews`. A
review applies to the revision in `expected`: when the record's own machine
next revises it, the review stops applying, and a review of a revision the
record has moved past is refused.

An edit or a review whose `expected` revision the record has moved past is
refused as a conflict (HTTP 409 from the service), and the error is not
retryable: sending the same request again is refused again. Read the record
again and send a new operation with its current revision.

Reindexing a changed chat keeps its records but marks changed evidence stale.
**Forgetting a cited chat also removes every dependent record**, including
records that cited that chat only in an older revision. A forgotten record
cannot be recreated by retrying an old request.

## Relate conclusions

To record that two records agree or disagree, use `record` with a new
`operation_id` and the `link` action:

```json
{
  "operation_id": "link-qdrant-choices-1",
  "action": "link",
  "expected": {"id": "SOURCE_ID", "revision": 1},
  "target": {"id": "TARGET_ID", "revision": 1},
  "relation": "contradicts"
}
```

`relation` is `supports` or `contradicts`. Both records must be established,
current, backed by matching evidence, and owned by the authenticated machine in the same scope. Ragabond
does not infer contradictions from wording or choose a winner.

A correction does not erase a disagreement. Retire or supersede a changed
claim: once either record is inactive, the conflict is no longer active.
Forgetting either record removes the link. Read links in both directions
through `get_record`'s `links`.

## Review an older chat

To review one chat by hand instead of running a backfill:

1. Call `get_extraction_checkpoint` with the chat ID and the scope in which
   you intend to save conclusions. It returns the current
   `source_fingerprint`, the last processed fingerprint (if any) and
   `up_to_date`.
2. Read the chat.
3. Call `extract_records` with that fingerprint, a stable `operation_id`, the
   same scope and chat ID, and up to 64 drafts. For each draft, pass record
   fields and `evidence` as in [Save a conclusion](#save-a-conclusion). Set
   `review: "candidate"` and cite messages from the reviewed chat.
   An empty `records` list records that the review found nothing to save.

If the chat changed during the review, the request is rejected: reread the
chat and submit a new operation. If only the response was lost, retry the
identical request with its original operation ID.

The checkpoint records the agent's claim to have reviewed that version, not
proof that it read every message or interpreted it correctly. Review the
candidates before establishing them.

## Projects

`recall_records` (with `format: "index"` too) and `list_records` read a
repository or folder scope as its project: every address the project is
known by, in any spelling, from every machine, and the calling machine's
folders in it. Each record they, `get_record` and the review queue return
keeps the `scope` it was saved under and gains `project` (`key`, `name`, and
the `colour` and `icon` the person chose); `recall_records` names the
scope's `project` too.

`projects` lists the group's projects, each with `aliases` (an earlier
address, a fork or a folder, `detected` for a rename Ragabond saw or `confirmed`
for one the person made) and `cases`: folders whose chats ran under
addresses that are not one project. Change something only when the person
asks:

```json
{"action": "join", "identifier": {"kind": "repository", "address": "kojah/atlas"}, "project": {"kind": "repository", "address": "team/globe"}}
{"action": "join", "identifier": {"kind": "folder", "node_id": "laptop", "path": "/home/you/old-atlas"}, "project": {"kind": "folder", "node_id": "laptop", "path": "/home/you/atlas"}}
{"action": "detach", "identifier": {"kind": "repository", "address": "kojah/atlas"}}
{"action": "describe", "project": {"kind": "repository", "address": "team/globe"}, "name": "Globe", "colour": "chart-3", "icon": "rocket"}
```

Detaching an address Ragabond joined by itself leaves it standing alone, so the
rename is not joined again. `describe` without a field clears it.

`move` re-scopes records, chosen by `records` (IDs) or by `from` (a scope,
covering its whole project) with optional `kind`, `after` and `before` (Unix
milliseconds, when the record was saved), to `to`:

```json
{"action": "move", "from": {"kind": "local_project", "path": "/home/you/scratch"}, "kind": "decision", "to": {"kind": "repository", "identity": "github.com/you/atlas"}}
```

The answer is a preview: `records` (each with `node_id`, `id`, `kind`,
`scope` and `revision`), counts by kind, and a `revision`. Nothing moves until
the same call is repeated with `"confirm": REVISION` after the person agreed;
a selection that changed in between is refused with a conflict, and the
agent previews again. A move takes at most 256 records. Each moved record
gains a revision with the same statement, saved time, sources, confirmations
and reviews, whose `moved_from` names the scope it left; moving it back
undoes the move. A repository or personal target takes records every machine
saved, each written under its own machine's record lock as reviews are; a folder or
chat target takes only the calling machine's records and counts the rest as
`elsewhere`.

## Back up records

[Portable `mash export` backups](backup.md) include records with their
revisions, evidence and confirmations. **Backups contain sensitive record text and quoted
evidence, as well as chats.**

A normal import creates a new owner and remaps record IDs and links. An
`import --keep-identity` restore retains IDs and retry receipts; retire the
original database before using the restored copy as its replacement.
