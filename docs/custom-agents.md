# Bring another agent's chats into Mash

Use the Python exporter SDK to bring another agent's conversations into Mash.
You can run a connector over a local pipe or index existing exports from the
local inbox. Both accept agent chats and their tool activity.

The SDK uses Pydantic for validation and filelock for writer exclusion. It
shares the `mash` namespace with Insights, but does not depend on Insights.
Installing the exporter does not install Insights' numerical
packages. PyPI publication is deferred; use the package from a Mash checkout.

## Run a pipe connector

Install the SDK in the Python environment that runs your connector. Use
`exporter.serve(discover, read)` as the entry point:

```python
from mash import exporter

source = exporter.Source(key="checkout-session", revision="1")


def discover(roots):
    return [source], True


def read(roots, offered):
    chat = exporter.Chat(id="checkout", title="Fix checkout")
    chat.add(exporter.Message(id="m1", role="user", text="Fix checkout"))
    return source, chat


exporter.serve(discover, read)
```

In a real connector, `discover` reads the supplied roots and returns stable
source keys and revisions. Change the revision when the source changes.
`read` returns the revision it actually read. Return a chat with the same
stable chat and message IDs on each read. Raise `exporter.InvalidChat` for
an incomplete read so Mash retains the previous history. To remove an
individual contribution, keep advertising the source with a new revision
and return `None` as its chat. Simply omitting a source from discovery
leaves its history in Mash.

Place the executable and a `connectors.toml` manifest in a directory you
control. On Linux and macOS the executable can be a script with an absolute
shebang pointing to the SDK's Python interpreter. On Windows use the
executable launcher for your Python entry point.

```toml
protocol = 1

[[connectors]]
id = "my-agent"
executable = "read-history"
```

Then name the package and history roots in Mash's configuration:

```toml
[connectors.my-agent]
package = "/home/you/connectors/my-agent"
roots = ["/home/you/.my-agent/history"]
```

Run `mash index --provider custom` and find the result with
`mash list-chats --exporter my-agent`. Mash runs the configured executable
with your local permissions. Reserve stdout for the protocol. Use
`Attachment.embedded` or `Attachment.external`
for attachments sent through the pipe.

Pipe connectors and the inbox use the configured exporter ID and the
source's original chat and message IDs to identify the same history.
Use one transport per exporter. While pipe connectors or their history are
present, deleting an inbox file leaves its indexed copy until explicitly
forgotten.

## Try the reference exporter

From a checkout, with Python 3.12 or later and `uv` installed, create
`history.csv`:

```csv
id,role,text,at
m1,user,How should we fix checkout?,1797100000000
m2,assistant,Start with the validation bug.,1797100001000
```

On Linux or macOS, install the SDK into its checkout environment with
`uv sync --project exporter --locked`. Create an executable `read-history`
script in the connector package, replacing the checkout path:

```bash
#!/bin/sh
exec /path/to/mash/exporter/.venv/bin/python /path/to/mash/exporter/examples/reference.py
```

Run `chmod +x read-history` in the package, then use the manifest above with
`id = "reference"`. Add the package and CSV under the same ID in Mash's
configuration:

```toml
[connectors.reference]
package = "/home/you/connectors/reference"
roots = ["/home/you/history.csv"]
```

Keep the other histories already listed there. Then index and search:

```bash
mash index --provider custom
mash search checkout --exporter reference
mash list-chats --exporter reference
```

Repeat the index as the CSV changes. Keep the filename and existing row IDs
stable so updates preserve the chat and message identities.

## Export Hermes Engineer

The Hermes example reads one profile's saved agent conversations, including
its Slack, scheduled-job and CLI sessions. Point it at the profile directory
that contains `state.db`:

```bash
uv run --project exporter/examples/hermes_engineer mash-hermes-engineer \
  --profile /path/to/hermes/profiles/engineering \
  --inbox /path/to/mash/inbox
```

It writes private snapshots under `INBOX/hermes-engineer` and prints a JSON
report with the exported chat count and any rejected sessions. Add
`[providers.custom]` with `roots = ["/path/to/mash/inbox"]` to Mash's
configuration, then run `mash index --provider custom`. Use
`--exporter hermes-engineer` to find these chats.

The example supports Hermes history schema 14, as used by Hermes v2026.6.5.
It opens SQLite read-only with its live WAL and reads a consistent snapshot;
do not copy only `state.db` out of a running Hermes installation. It preserves
text dialogue, recorded system context, tool calls and results in insertion
order. Rewound rows and metadata-only transcript rows are excluded. Explicit
compression continuations remain linked; a parent session alone is insufficient
to label a subagent. Gateway channel and thread facts are kept where recorded,
and the exporter never treats a session's user as every message's author.

Run the command again to include new messages or corrections with the same IDs.
Each chat replaces its earlier snapshot atomically. An unsupported row, including
structured multimodal content or observed-only context, leaves that chat's
earlier export intact and makes the command exit unsuccessfully. The example
starts no background job, fetches nothing from Slack and does not prune export
files when a source session disappears.

## Write your own exporter

In your Python project, install this checkout's `exporter` directory with
`uv add /path/to/mash/exporter`. The import is:

```python
from mash import exporter

inbox = exporter.Inbox("my-agent")
chat = exporter.Chat(id="session-42", title="Fix checkout")
chat.add(exporter.Message(id="m1", role="user", text="Fix checkout", parent=""))
chat.add(exporter.Message(id="m2", role="assistant", text="Done", parent="m1"))
inbox.write(chat, complete=True)
```

Use the source's stable chat and message IDs. If it has no message IDs,
`exporter.derive_id(chat_id, stable_source_key)` derives one from a persistent
source key. Repeated identical text needs distinct keys, and editing text must
not change its identity. Do not derive identity from the current display order.

`parent=None` follows the preceding message, `parent=""` starts a root, and
another value names an earlier message in the chat. A chat's `parent` marks
it as an explicitly recorded subagent of another chat from this exporter.
Times such as `Message.at` and `Chat.started_at` are Unix milliseconds.

Keep tool activity separate from dialogue:

```python
chat.add(exporter.ToolCall(
    id="call-1", name="shell", arguments={"command": "run tests"},
    result="Tests passed", duration_ms=120,
))
inbox.write(chat, complete=True)
```

Tool arguments and results remain viewable and available to analytics. They
are excluded from searchable dialogue. `duration_ms` is a measurement the
source recorded; `started_at` and `completed_at` describe actual tool execution,
not the time between conversation messages.

When calls and results arrive separately, leave `ToolCall.result` unset and
add each result at its actual position in the history:

```python
chat.add(exporter.ToolCall(id="call-2", name="shell", arguments={}, at=1000))
chat.add(exporter.ToolResult(id="result-row-3", call_id="call-2", text="OK", at=1200))
```

The result's `id` is its stable message ID; `call_id` links it to the invocation.
This also preserves the order of parallel calls whose results finish out of order.

## Record source context and attachments

When an agent records where its chat took place, provide those facts as optional
metadata. Supply participant and message identifiers only when the source
actually recorded them for that message:

```python
origin = exporter.ChatOrigin(
    platform="slack", conversation="thread", channel_id="C123", thread_id="123.456"
)
chat = exporter.Chat(id="session-42", origin=origin)
chat.add(exporter.Message(
    id="m1", role="user", text="See the screenshot",
    participant=exporter.Participant(id="U123", name="James"),
    source_message_id="123.456",
    attachments=[exporter.Attachment.external(name="screen.png", media_type="image/png")],
))
inbox.write(chat, complete=True)
```

For a session explicitly continued from another, set `ChatOrigin.continued_from`
to that source chat's ID. This is separate from the `parent` subagent marker.
It does not join the chats or invent missing conversation history.

An external attachment keeps its name and media type; Mash does not fetch it.
`Attachment.embedded(name=..., media_type=..., data=...)` accepts up to 4 MiB
of bytes. `Attachment.file(name=..., media_type=..., path=...)` accepts an
absolute `pathlib.Path`. Mash applies its configured attachment sharing and
allowed-roots rules when it indexes either kind. Export files and retained
attachments can contain private history; keep their directory private.

Snapshots with provenance use inbox format 2 and require a Mash that supports
it. For append logs that will include message provenance, pass
`provenance=True` to `inbox.append`; a log with chat origin selects format 2
automatically. Existing format 1 snapshots and logs remain supported. To add
provenance to an existing format 1 log, replace it using `inbox.write` with
the complete chat before appending with the format 2 setting.

## Append a growing conversation

Start a long conversation in append mode and reopen it as new events arrive:

```python
metadata = exporter.Chat(id="long-session", title="Growing chat")
with inbox.append(metadata.id, metadata) as log:
    if not log.contains("m1"):
        log.add(exporter.Message(id="m1", role="user", text="Start here"))
```

Each addition publishes a complete prefix. Mash ignores an unfinished tail,
and reopening the writer discards it. A failed write makes that handle unusable;
reopen it and check committed IDs before continuing. Use `inbox.write` to
correct a log or its metadata; it replaces the log atomically without creating
a second source. A chat started as a JSON snapshot continues using `write`.

`complete=True` means the export contains all known source history, even if
the conversation is still growing. If reading the source failed or returned
only part of it, write with `complete=False`; Mash retains the earlier good
chat and reports the incomplete export. Missing IDs, repeated IDs, invalid
parents and oversized data raise `exporter.InvalidChat` before writing.

Each exporter has its own identity namespace. Forgetting an exported chat in
Mash is persistent: exporting it again does not bring it back. The SDK never
reads or changes Mash credentials or contacts the service.

## Inspect ingestion problems

After indexing, read the local report:

```python
status = inbox.status()
if status is not None:
    print(status.checked_at, status.files, status.rejected)
    for problem in status.problems:
        print(problem.file, problem.reason)
```

No report means Mash has not completed a scan for this exporter. Its timestamp
describes that scan, not coverage of changes written later. A custom configuration
directory can be supplied through `inbox.status(reports=...)`, naming its
`ingestion/inbox-reports` folder. `mash status` also includes these reports.
The dashboard's Agents page shows the same reports and lists each exporter by
name. In Insights' Agent field, use `custom:my-agent` for one exporter, or
`custom` for all exported agents.

## Write the format from another language

The interchange accepts versions 1 and 2; version 2 adds source provenance.
Its authoritative JSON Schemas ship with the SDK:
[snapshot schema](https://github.com/mashhq/mash/blob/main/exporter/src/mash/exporter/schemas/snapshot.json)
and [append-record schema](https://github.com/mashhq/mash/blob/main/exporter/src/mash/exporter/schemas/record.json).
Rust generates them; both readers and writers are checked against shared fixtures.

Write a regular file in `INBOX/EXPORTER/NAME.json` or `NAME.jsonl`, using one
source per chat. Exporter names are 1–64 lowercase ASCII letters, digits,
hyphens or underscores, starting with a letter or digit. The header's exporter
must match the directory. Symlink sources and nested directories are ignored.
Snapshots contain `header` and `messages`; replace the whole file atomically.
The header carries `version`, `exporter`, `chat` and `coverage`. Chat IDs belong
to that exporter; message IDs belong to that chat. Neither depends on filenames
or message order. Timestamps are Unix milliseconds. Consecutive message
`ordinal` values start at zero. A `context` is `root`, `linear`, or `parent`
with the ID of an earlier message. Tool results have role `tool` and empty
`dialogue_text`; they remain available to view without becoming search text.

An append log starts with one `header` record, then `message` and `commit`
records. A commit names the total `messages` count, including earlier commits.
End every record with a newline and flush it durably before reporting success.
Mash reads only the last committed prefix; an interrupted suffix is retained
for the writer to repair. Never change earlier records in append mode. Replace
the source atomically to correct earlier history or chat metadata.

Files are limited to 256 MiB, chats to 100,000 messages, message content to
4 MiB, and IDs to 256 UTF-8 bytes. Discovery accepts at most 128 exporters and
10,000 chat files per exporter, with additional bounds on directory entries.
An invalid or incomplete file keeps its earlier contribution and is reported
for that exporter. Export only agent conversations; general documents and
external content feeds are outside Mash's history model.
