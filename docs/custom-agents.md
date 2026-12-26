# Bring another agent's chats into Ragabond

Use the Ragabond Connector SDK to bring another agent's conversations and tool
activity into Ragabond over a local pipe. You can also import existing inbox files.

The SDK uses Pydantic for validation. It
shares the `mash` namespace with Insights, but does not depend on Insights.
Installing the connector SDK does not install Insights' numerical
packages. PyPI publication is deferred; use the package from a Ragabond checkout.

## Run a pipe connector

Install the SDK in the Python environment that runs your connector. Use
`connector.serve(discover, read)` as the entry point:

```python
from mash import connector

source = connector.Source(key="checkout-session", revision="1")


def discover(roots):
    return [source], True


def read(roots, offered):
    chat = connector.Chat(id="checkout", title="Fix checkout")
    chat.add(connector.Message(id="m1", role="user", text="Fix checkout"))
    return source, chat


connector.serve(discover, read)
```

In a real connector, `discover` reads the supplied roots and returns stable
source keys and revisions. Change the revision when the source changes.
`read` returns the revision it actually read. Return a chat with the same
stable chat and message IDs on each read. Raise `connector.InvalidChat` for
an incomplete read so Ragabond retains the previous history. To remove an
individual contribution, keep advertising the source with a new revision
and return `None` as its chat. Simply omitting a source from discovery
leaves its history in Ragabond.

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

Then name the package and history roots in Ragabond's configuration:

```toml
[connectors.my-agent]
package = "/home/you/connectors/my-agent"
roots = ["/home/you/.my-agent/history"]
```

Run `mash index --connector my-agent` and find the result with
`mash list-chats --connector my-agent`. On Linux, separately installed connectors require
`bubblewrap` at `/usr/bin/bwrap` and kernel support for its namespaces. Ragabond
mounts the package and history roots read-only and gives the connector a
private network namespace. This includes packages that replace a shipped reader.
System binaries and libraries are available read-only.
Use `runtime_paths` in the node's connector configuration to grant read-only
access to specific extra files or directories, such as a Python environment
or SDK checkout. The connector receives only `roots` as its history inputs.
Separately installed connectors use `sandbox-exec` on macOS and AppContainer
on Windows to restrict file and network access. On Windows, use local history
paths and a native executable entry point. Ragabond needs permission to grant the
connector access to its package, roots, and configured runtime paths.
On Linux and macOS, each connector has a per-process CPU-time limit, and Ragabond
stops child processes in the connector's process group when the connection ends.
On Windows, the connector and its child processes share a 4 GiB
committed-memory limit. Ragabond stops those processes when the connection ends.

Reserve stdout for the protocol. Use
`Attachment.embedded` or `Attachment.external`
for attachments sent through the pipe.

Pipe connectors and the inbox use the configured connector ID and the
source's original chat and message IDs to identify the same history.
Use one transport per connector. If you already indexed files from the Python
SDK, [move that history to your connector](#move-legacy-inbox-history-to-a-connector)
before running it for the first time.

## Try the reference connector

From a checkout, with Python 3.12 or later and `uv` installed, create
`history.csv`:

```csv
id,role,text,at
m1,user,How should we fix checkout?,1797100000000
m2,assistant,Start with the validation bug.,1797100001000
```

On Linux or macOS, install the SDK into its checkout environment with
`uv sync --project connector-sdk --locked`. Create an executable `read-history`
script in the connector package, replacing the checkout path:

```bash
#!/bin/sh
exec /path/to/mash/connector-sdk/.venv/bin/python /path/to/mash/connector-sdk/examples/reference.py
```

Run `chmod +x read-history` in the package, then use the manifest above with
`id = "reference"`. Add the package and CSV under the same ID in Ragabond's
configuration:

```toml
[connectors.reference]
package = "/home/you/connectors/reference"
roots = ["/home/you/history.csv"]
runtime_paths = ["/path/to/mash/connector-sdk"]
```

On Linux, point the virtual environment at an installed system Python 3.12
or later, or add the managed Python installation directory to `runtime_paths`.
If `.venv/bin/python` points through a version alias, use that alias in the path
so the virtual environment can find it inside the sandbox.

Keep the other histories already listed there. Then index and search:

```bash
mash index --provider custom
mash search checkout --connector reference
mash list-chats --connector reference
```

Repeat the index as the CSV changes. Keep the filename and existing row IDs
stable so updates preserve the chat and message identities.

## Connect Hermes Engineer

The Hermes example reads one profile's saved agent conversations, including
its Slack, scheduled-job and CLI sessions. Point it at the profile directory
that contains `state.db`. From a Ragabond checkout on Linux or macOS, install the
example into its checkout environment:

```bash
uv sync --project connector-sdk/examples/hermes_engineer --locked
```

Create a connector package with the manifest from [Run a pipe
connector](#run-a-pipe-connector), setting `id = "hermes-engineer"` and
`executable = "read-history"`. Save this as `read-history` in the same directory
and run `chmod +x read-history`:

```bash
#!/bin/sh
exec /path/to/mash/connector-sdk/examples/hermes_engineer/.venv/bin/mash-hermes-engineer
```

In Ragabond's configuration, point the connector at a single Hermes profile:

```toml
[connectors.hermes-engineer]
package = "/home/you/connectors/hermes-engineer"
roots = ["/home/you/.hermes/profiles/engineering"]
runtime_paths = ["/path/to/mash/connector-sdk"]
```

Run `mash index --provider custom`, then list the chats with
`mash list-chats --connector hermes-engineer`. If Hermes already wrote files to
the inbox, follow [the handover steps](#move-legacy-inbox-history-to-a-connector) first.

The example supports Hermes history schema 14, as used by Hermes v2026.6.5.
It opens SQLite read-only with its live WAL and reads a consistent snapshot;
do not copy only `state.db` out of a running Hermes installation. It preserves
text dialogue, recorded system context, tool calls and results in insertion
order. Rewound rows and metadata-only transcript rows are excluded. Explicit
compression continuations remain linked; a parent session alone is insufficient
to label a subagent. Gateway channel and thread facts are kept where recorded,
and the connector never treats a session's user as every message's author.

Run indexing again to include new messages or corrections with the same IDs.
An unsupported row, including structured multimodal content or observed-only
context, leaves that chat's earlier indexed history intact. The connector reads
only saved local history. A session that disappears from Hermes stays in Ragabond
until you forget it.

## Write your own connector

In your Python project, install this checkout's `connector-sdk` directory with
`uv add /path/to/mash/connector-sdk`. The import is:

```python
from mash import connector

chat = connector.Chat(id="session-42", title="Fix checkout")
chat.add(connector.Message(id="m1", role="user", text="Fix checkout", parent=""))
chat.add(connector.Message(id="m2", role="assistant", text="Done", parent="m1"))
```

Use the source's stable chat and message IDs. If it has no message IDs,
`connector.derive_id(chat_id, stable_source_key)` derives one from a persistent
source key. Repeated identical text needs distinct keys, and editing text must
not change its identity. Do not derive identity from the current display order.

`parent=None` follows the preceding message, `parent=""` starts a root, and
another value names an earlier message in the chat. A chat's `parent` marks
it as an explicitly recorded subagent of another chat from this connector.
Times such as `Message.at` and `Chat.started_at` are Unix milliseconds.

Keep tool activity separate from dialogue:

```python
chat.add(connector.ToolCall(
    id="call-1", name="shell", arguments={"command": "run tests"},
    result="Tests passed", duration_ms=120,
))
```

Tool arguments and results remain viewable and available to analytics. They
are excluded from searchable dialogue. `duration_ms` is a measurement the
source recorded; `started_at` and `completed_at` describe actual tool execution,
not the time between conversation messages.

When calls and results arrive separately, leave `ToolCall.result` unset and
add each result at its actual position in the history:

```python
chat.add(connector.ToolCall(id="call-2", name="shell", arguments={}, at=1000))
chat.add(connector.ToolResult(id="result-row-3", call_id="call-2", text="OK", at=1200))
```

The result's `id` is its stable message ID; `call_id` links it to the invocation.
This also preserves the order of parallel calls whose results finish out of order.

## Record source context and attachments

When an agent records where its chat took place, provide those facts as optional
metadata. Supply participant and message identifiers only when the source
actually recorded them for that message:

```python
origin = connector.ChatOrigin(
    platform="slack", conversation="thread", channel_id="C123", thread_id="123.456"
)
chat = connector.Chat(id="session-42", origin=origin)
chat.add(connector.Message(
    id="m1", role="user", text="See the screenshot",
    participant=connector.Participant(id="U123", name="James"),
    source_message_id="123.456",
    attachments=[connector.Attachment.external(name="screen.png", media_type="image/png")],
))
```

For a session explicitly continued from another, set `ChatOrigin.continued_from`
to that source chat's ID. This is separate from the `parent` subagent marker.
It does not join the chats or invent missing conversation history.

An external attachment keeps its name and media type; Ragabond does not fetch it.
`Attachment.embedded(name=..., media_type=..., data=...)` accepts up to 4 MiB
of bytes. Ragabond applies its configured attachment sharing rules when it indexes
the chat.

Use the same source, chat and message IDs for a growing conversation. Advertise
the new revision and send the chat with the new messages at the end. Ragabond tracks
the acknowledged history and sends only the change downstream when it can.

Each connector has its own identity namespace. A forgotten chat stays forgotten
if the connector submits it again. The SDK never
reads or changes Ragabond credentials or contacts the service.

## Move legacy inbox history to a connector

Stop the process writing the old inbox files. Use the same ID in your connector manifest
and configuration. Have the connector use each original chat ID as its
`Source.key` and preserve the original message IDs. Before indexing the
connector for the first time, add the inbox root using the same path you
previously configured in `[providers.custom]`.

```toml
[connectors.hermes-engineer.legacy_inbox]
root = "/home/you/.mash/inbox"
format = "snapshot"
```

Use `format = "append-log"` if the old inbox files use JSONL append logs.
For a mix of formats, set the usual format and add overrides with the original
chat IDs, for example `formats = { "session-42" = "append-log" }`.

Run `mash index --provider custom --all-history`. When the connector provides
a complete chat, Ragabond updates the same indexed contribution. Chats the
connector has yet to read stay searchable. Ragabond records the handover locally,
so disabling the connector leaves the migrated source out of later inbox
scans. Other inbox sources can still be indexed. Keep the old files for
recovery. This handover recognizes the filenames created by the old Python
SDK.

## Import existing inbox files

For existing inbox exports, point `[providers.custom]` at the inbox with
`roots = ["/path/to/mash/inbox"]`, then run `mash index --provider custom`.
`mash status` and the dashboard's Agents page show the last inbox scan and
its file errors. In Insights' Agent field, use `custom:my-agent` for one
connector, or `custom` for all custom agents.

The interchange accepts versions 1 and 2; version 2 adds source provenance.
Its authoritative JSON Schemas ship with the SDK:
[snapshot schema](https://github.com/ragabondhq/ragabond/blob/main/connector-sdk/src/mash/connector/schemas/snapshot.json)
and [append-record schema](https://github.com/ragabondhq/ragabond/blob/main/connector-sdk/src/mash/connector/schemas/record.json).
Rust generates them; both readers and writers are checked against shared fixtures.

Ragabond reads regular files in `INBOX/EXPORTER/NAME.json` or `NAME.jsonl`, using one
source per chat. Exporter names are 1–64 lowercase ASCII letters, digits,
hyphens or underscores, starting with a letter or digit. The header's exporter
must match the directory. Symlink sources and nested directories are ignored.
Snapshots contain `header` and `messages`.
The header carries `version`, `exporter`, `chat` and `coverage`. Chat IDs belong
to that exporter; message IDs belong to that chat. Neither depends on filenames
or message order. Timestamps are Unix milliseconds. Consecutive message
`ordinal` values start at zero. A `context` is `root`, `linear`, or `parent`
with the ID of an earlier message. Tool results have role `tool` and empty
`dialogue_text`; they remain available to view without becoming search text.

An append log starts with one `header` record, then `message` and `commit`
records. A commit names the total `messages` count, including earlier commits.
Ragabond reads only the last committed prefix of a log.

Files are limited to 256 MiB, chats to 100,000 messages, message content to
4 MiB, and IDs to 256 UTF-8 bytes. Discovery accepts at most 128 exporters and
10,000 chat files per exporter, with additional bounds on directory entries.
An invalid or incomplete file keeps its earlier contribution and is reported
for that connector. Export only agent conversations; general documents and
external content feeds are outside Ragabond's history model.
