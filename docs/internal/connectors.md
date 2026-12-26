# History connectors

Mash distributions include seven reader entries in a connector package alongside
the host. The manifest declares each reader's executable and arguments and the
package's protocol version. Node configuration supplies the history roots.
Separately installed packages use the same process protocol. Existing provider
IDs remain part of stored history and the public API.
The seven agent readers are the Python implementations in `connector-sdk`,
packaged as the self-contained `mash-agent-connector-py` executable; their
behaviour is pinned by the parity harness in that directory. The Rust
`mash-agent-connector` executable now serves only the legacy inbox migration
reader, declared with the same executable and argument fields under
`[legacy_inbox]`. A distribution may place that entry in a package of its own.
[Issue #458](https://github.com/mashhq/mash/issues/458)

## Upstream release canaries

The [Connector release canaries](../../.github/workflows/connector-canaries.yml)
workflow polls stable release feeds hourly at minute 17. It records versions
for six of the seven bundled readers and tracks the distinct writer channels
below. The Grok Build reader (`grok`) has no release canary yet; a synthetic
session store covers it in the reader's tests.
Run `just connector-canary releases` to see the same version matrix locally.

| Reader | Release channels | Capture |
| --- | --- | --- |
| Codex | `codex` | Linux CLI with a loopback fixture model |
| Claude Code | `claude-code` | Linux CLI with a loopback fixture model |
| OpenCode | `opencode-v1`, `opencode` | Linux CLI with a loopback fixture model |
| Copilot | `copilot`, `copilot-vscode` | Linux CLI with `COPILOT_GITHUB_TOKEN`, native VS Code workbench with a fixture model |
| Cursor | `cursor-agent`, `cursor-ide` | Linux Agent with `MASH_CANARY_CURSOR_API_KEY`, desktop fixture replay |
| Antigravity | `antigravity-cli`, `antigravity`, `antigravity-ide` | Linux CLI with a loopback fixture model, desktop fixture replay |

The capture job installs the exact CLI version, checks its version output, and
uses a disposable profile. It asks the agent to read a synthetic file and
then resumes the conversation. The bundled connector reads each revision
over its normal framed pipe. The probe checks both prompts and replies,
stable chat and message IDs, and a linked tool call and result. The desktop
Antigravity probes check dialogue and identity.

The fixture model returns scripted API responses and checks that the agent
actually read the file. The pinned upstream binary still writes and resumes
the native history. This verifies reader compatibility without a paid model
call or account for those channels. Antigravity CLI uses the publisher's
current Linux manifest and verifies its archive checksum. To replay a prior
release after the manifest advances, use a synthetic fixture from that release.
The VS Code canary uses a disposable extension and runs the released
workbench headlessly. It reopens the saved local chat in a second editor
process before sending the follow-up. This exercises the editor's chat
catalog and transcript writes. Copilot CLI has its own probe. The VS Code
probe verifies the checksum from the current stable Linux update manifest.

Scheduled runs reuse an exact-version verdict from the Actions cache when
available. When the release set and credential availability match a reported
run, the hourly workflow finishes after discovery. Use manual dispatch to
force a new attempt or test an exact version.
Missing credentials, unavailable binaries, and desktop releases awaiting
capture are reported as `capture_unavailable`. Only a captured session the
reader cannot verify becomes a `reader_failure` and creates a deduplicated
issue. The report artifact has the version and fixed diagnostic text. The
captured history and model output stay out of public workflow artifacts.

To reproduce with a CLI, run the same probe locally. Set a provider credential
in a disposable test environment to use a live model. The wrapper accepts the
provider's usual environment variable, such as `OPENAI_API_KEY`. Use a new
private directory with `--keep` when you need the native files for debugging.

```bash
python3 tools/build-connector-python.py target/debug/mash-agent-connector-py
just connector-canary capture codex VERSION \
  --reader target/debug/mash-agent-connector-py --keep /path/to/private-canary
```

For a desktop writer, use the exact release and a fresh authenticated profile.
Create `canary.txt` with the value `MASH_CANARY_READ_VALUE_7831` in a scratch
workspace. Ask `MASH_CANARY_FIRST. Read canary.txt and reply with its exact
contents.` Close the writer and copy the native history root, including any
SQLite WAL, into `before/`. Open the same session and ask
`MASH_CANARY_SECOND. Reply again with the exact value you read.` Close the
writer and copy its history into `after/`. Keep the same root names in each
copy so the probe can replay them at an identical path.

```bash
just connector-canary verify antigravity VERSION \
  --reader target/debug/mash-agent-connector-py \
  --before /path/to/private-canary/before/* --after /path/to/private-canary/after/*
```

For a reviewed synthetic fixture checked into
`fixtures/connector-canaries/NAME/`, dispatch the workflow with the channel,
exact version and fixture name. Run the manual
[repair workflow](../../.github/workflows/connector-canary-repair.md) with the
failed run ID and channel to get a diagnosis and a patch when the agent can
reproduce the failure. It checks the source run's provenance and keeps the
patch in an artifact for review. Package an approved fix using the signed
reader procedure below.

## Signed packages

A separately installed package has a `connectors.toml` declaring one
connector and a `package.toml` declaring its ID, an increasing integer
`revision`, and every payload file. Keys in `files` are relative paths with
forward slashes. Each entry supplies `bytes` and the lowercase hexadecimal
`blake3` digest. Set `executable = true` for programs that need execute
permission on Unix. Include the manifest in the file list and sign
`package.toml` with `minisign -Sm package.toml`. Distribute the resulting
`package.toml.minisig` beside it. Give the operator the publisher's public key
through a trusted channel.

The local registry pins the chosen key and the signed metadata for each
installed reader. Updates require a higher signed revision for the same ID
and key. Mash stages and verifies the files before updating the registry,
then verifies installed files before it starts a child. Older revisions stay
on disk so an in-flight child can finish using the files it started with.
An installed package for an existing provider ID replaces that reader from
the distribution. Its roots and canonical identity still come from the
provider configuration. Custom connectors take their roots at installation.
Use `bash tools/sign-connector-reader.sh READER_EXECUTABLE ID REVISION
MINISIGN_KEY OUTPUT_DIRECTORY` to package one shipped reader from its built
`mash-agent-connector` executable. The executable and package are specific
to the target OS and architecture.

## Process and data boundaries

The index watcher keeps one reusable child per enabled connector. The pipe to its
standard input carries configuration and commands. Standard output carries
frames with a four-byte little-endian length and a typed JSON payload.
Standard error carries diagnostics. The host checks a frame's length before
allocating its payload and checks its message type before handling it.
Diagnostics shown to users are bounded and masked.

An initial scan emits stable source keys and opaque source revisions. It ends with an explicit coverage result so that a crash or incomplete discovery cannot be interpreted as a complete scan. Each requested source read emits typed chat metadata followed by bounded message batches, then the source's final revision.

Readers can advertise `read_current` to capture a newer verified revision of
the same source. Discovery still selects the source to read. A `read_current`
request takes a fresh stamp when the reader starts, and the final reply
reports the revision that was actually verified. The host uses that revision
for the upload and its checkpoint. Exact reads still require the discovery
revision to match.

If a connector exits or stops responding mid-read, Mash discards the
unverified snapshot, finishes that scan as incomplete, and continues indexing
the other connectors. An acknowledged source can still be reused by its
checkpoint on the next pass. When another reader made progress, the index
result includes the interrupted connector and its failure reason. A
single-reader invocation still returns its error.

Starting a scan, staging data and observing unchanged sources leave the stored
search projection in place. The pending history head still marks search coverage
as stale. When a scan finishes without changing history, Mash can reuse a matching
projection. A replay or a finish with missing views can still repair publication.

The shipped reader advertises `read_batch` in its hello reply. Mash uses
`[index].parallel_reads` to limit the number of sources it requests at once.
The reader parses those sources concurrently and returns each source's
complete reply stream in request order. Mash can stage the next reply in the
batch while uploading the current one. Uploads and checkpoint advancement
follow scan order. If the service rejects a delta, Mash resends the verified
snapshot before uploading the next source. A connector without the batch
capability receives individual read requests.

Set `MASH_TRACE=1` when profiling an index pass. The `connector_read_plan`
span measures checkpoint planning. Within `connector_capture`,
`connector_snapshot` covers the wait for the worker and staging of its reply.
`connector_stage_batch` shows the staging work inside `connector_read`.
Within `connector_publish`, `connector_enqueue` covers saving verified
commands to the durable queue. `ingestion_drain` covers delivery and
acknowledgement, with an `ingestion_upload` span per attempt and a nested
HTTP request span. The worker
can parse later sources while the host delivers an earlier one.
The HTTP trace ID connects that attempt to the server's admission, body decode
and `service_ingestion` spans. The latter records the command kind and separates
the machine lock, PostgreSQL transaction stages, and search coverage checks and
publication. The spans omit source and message payloads.

The shipped Claude Code and Codex readers can keep a disposable parse cache
for append-only JSONL files. Mash gives them a private directory under the
local ingestion queue after they advertise `parse_cache`. The reader locks
its cache, validates the retained prefix against the source, and associates
the saved parse with its own executable. An unavailable or incompatible
cache falls back to a full read. Mash opens the cache when a source with
an acknowledged checkpoint needs rereading, so the first backfill doesn't
write a separate parse cache. Upload checkpoints still advance on the service's
receipt.

Under `index --watch`, Mash sends `watch_push` to readers that advertise the
capability in `hello`. The reader acknowledges the request after attaching
filesystem notifications, then emits `changed` events on the same pipe that
carries scan and read replies. Mash coalesces those events and owns debouncing
and periodic reconciliation. Readers that only support scans also reuse
their process and pick up changes during periodic reconciliation. If a reader
loses its subscription or closes the subscribed pipe, the scheduler wakes.
A later pass can open a new process and reconcile history against its last
acknowledged checkpoint once that reader's restart delay has elapsed.

The host maps connector identities to canonical source and chat identities. The host validates ancestry and attachment references, applies masking, computes deltas, and writes to the existing durable upload queue. Connector code receives no service token or database connection. Mash commits its source checkpoint after the corresponding service receipt, and can replay unacknowledged items after a restart. Outbound calls to the authenticated Mash service keep their existing protocol.

## Existing installations

Ship the seven reader entries through the normal installers and service artifacts. The Unix artifact fetch places the reader package beside the fetched `mash`. A Linux native rollout stages the package in the candidate's release directory, so the launch pointer selects the matching executable and readers together. Use manifest-declared migration mappings to retain existing history paths, provider IDs, source keys, chat IDs and message IDs. Disable or remove a connector without deleting already indexed history. Preserve the existing uploader and its checkpoints until worker reads prove equivalent against old and new fixtures. Move existing scans and watches to the process path before removing the in-process readers.

Mash loads the declarations it can read and reports a missing or invalid reader
by ID in status and indexing. Duplicate declarations leave that ID unavailable.
Other readers in the same or neighboring packages can still index and watch.

Release manifests declare the default history locations offered during setup
and in Settings. Each location is relative to the user's home, configuration,
data, editor data, or an absolute path from a named environment variable.
Setup offers existing locations for available readers. Saved source roots
still come from the node configuration, and separately installed connectors
read the roots the operator approved.

The Python `mash.connector` package provides a process entry point for custom
readers. It keeps the chat and message models and their identity rules, and
uses the same pipe protocol as other connectors.

For explicitly configured legacy inbox roots, the bundled reader package
also declares an importer for existing snapshots and committed append logs.
It uses the same pipe, watcher and upload queue, keeps the old source and
message identities, and reports malformed files while continuing to read
other files. Its configuration includes the retired exporters to skip.

A connector can take over history written by the old Python SDK. Its
`legacy_inbox` configuration supplies the original root and export format,
and its pipe source key must be the original chat ID. The host derives the
SDK's old filename and reuses the inbox contribution's source key. The queue
records this choice before publication, and later inbox scans skip the same
exporter even if the connector is disabled. Other exporters keep their own
inbox history.

## Supervision and measurement

The watcher counts startup, subscription and protocol failures per reader.
It reports the latest failure and applies minimum restart delays of one,
two, four and eight seconds while other readers continue. Five failures
within five minutes stop that reader until the watcher restarts or its
connector specification changes. An interrupted scan stays incomplete.
An invalid custom package is reported in the scan result while the other
readers continue.

On Linux and macOS, each connector starts with a 30-minute CPU-time budget over
the life of that process. Linux also applies a 4 GiB address-space ceiling.
The kernel notifies the process when it exhausts its CPU budget and terminates
it within another five CPU seconds if it keeps running. Stricter inherited
limits take precedence. Connector health records a CPU-limit termination when
the operating system reports it.

On Linux and macOS, Mash starts each connector in a private process group.
When the connector exits or Mash drops the connection, Mash stops descendants
that remain in that group.
On macOS, Mash samples the group's physical memory footprint once per second
and stops the group if the measured total exceeds 4 GiB. Connector health
shows the measured budget overrun. Allocations can grow between samples.

On Windows, a Job Object gives a connector and its child processes a shared
4 GiB committed-memory ceiling and a 30-minute user-mode CPU budget. Windows
terminates the job when that CPU budget runs out, and connector health reports
the reason. The launcher passes the connector its own standard pipes. For a
Windows batch file, Mash uses the standard shell launch for release readers and
assigns the suspended process before resuming it. Closing the job ends those
processes, including when a failed scan or an expired deadline drops the
connection.

Package signatures establish publisher and content identity. On Linux, Mash
starts separately installed packages with Bubblewrap in separate file, network and
process namespaces. Its package, approved roots, explicit runtime paths and
system runtime files are read-only. Scratch space is private and bounded.
On macOS, Mash starts separately installed packages with the system's
`sandbox-exec`. The profile gives read-only access to the package, approved
roots, explicit runtime paths and system runtime files, and denies network
access. For scripts whose interpreter is outside the system paths, use an
absolute shebang and include the interpreter and its dependencies in the
configured runtime paths. The launcher is deprecated by Apple, and Mash
reports a launch failure if it is unavailable or rejects the profile.
The macOS scratch directory belongs to one connector process and its parse
cache and is removed when Mash drops that process.
On Windows, separately installed connectors run in an AppContainer with no
network capabilities. The entry point is a native executable. Mash grants
read access to the approved local history paths and read and execute access
to the package and configured runtime paths. The connector uses the
AppContainer profile's temporary directory. Mash records each grant before
applying it. It revokes the grant when the process ends or when it recovers
an abandoned profile before the next launch of that connector. If a recorded
path now points to a different file or directory, recovery preserves the
journal and reports the failed cleanup.

Runtime paths come from the node configuration. When an approved path changes
identity, the watcher starts a child with the updated permissions. Packages
installed alongside the executable by a Mash release use the ordinary host
launch path. A separately installed replacement for a release reader uses
the platform's connector sandbox where available.

Compare identical Codex histories through both paths with fresh service databases and identical search settings. Record time until history is queryable and time until search is ready. Pair that with warm incremental latency, connector memory and crash recovery. A reader-only Xenia prototype sent 280 MiB of normalized frames from 110 real chats and added 0.4 seconds in the reader stage. It excluded service writes and search publication, so it cannot establish the backfill budget.

The lexical-only fixtures create 12,000 Codex messages in either 24 or 96
chats. They measure first index, a no-change pass and a one-message append,
and verify history and lexical search after each write. Compare them to
measure how per-chat work scales at the same message count. Configure
[disposable PostgreSQL and Qdrant](verification.md#postgresql-and-qdrant-service-acceptance)
before running it. On Xenia, run the Cargo commands through `agent-test`.

```bash
cargo build --locked -p mash-ingest --bin mash-agent-connector
bash tools/stage-connector-readers.sh "${CARGO_TARGET_DIR:-target}/debug"
cargo nextest run --locked -p mash-integration --lib --run-ignored ignored-only \
  --nocapture -E 'test(=indexing::native::backfill_measure::benchmark_cold_and_incremental_codex_index)'
```

Add `_many_chats` to the test name for the 96-chat workload.

Set `MASH_TRACE=1` for a separate diagnostic run. Use the same build profile
and trace settings on both revisions when comparing elapsed times.
