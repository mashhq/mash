# Include older chats and search by meaning

## Add older history

On a new setup, Ragabond reads history that your agents updated in the last 90
days. A recently updated conversation can contain older messages. To include
earlier conversations still on disk:

```sh
mash index --all-history
```

To go back a fixed number of days instead:

```sh
mash index --since-days 365
```

To refresh just one agent's history:

```sh
mash index --provider codex
```

The provider names are `claude-code`, `codex`, `opencode`, `copilot`, `cursor`,
`grok` and `antigravity`.

To select installed readers by their IDs, use `mash index --connector ID`.
Repeat `--connector` to select multiple readers. The same selection works
with `mash index --watch`.

Indexing uploads accepted history to your configured Ragabond service. Start the
[Compose stack](local-search.md) first and check the command's final result for
errors. Your original history files stay with their agents.

## Install a signed history connector

Obtain the connector's package directory and its publisher's Minisign public
key through a channel you trust. Choose the folders it should read.

```sh
mash connectors install ./connector-package --key ./publisher.pub --root /absolute/history/folder
mash index --connector CONNECTOR_ID
```

Check the installed connector in `mash status` or on the dashboard's **Agents**
page. To install a newer revision from the same publisher, use its connector ID.

```sh
mash connectors update CONNECTOR_ID ./new-connector-package
```

Ragabond verifies the package before activating it. An update keeps the same
source folders and indexed history. A running watcher picks up the new
revision on its next pass.

To replace a shipped reader, install a package signed for its existing ID,
such as `codex`. Omit `--root`. Ragabond uses the folders already configured for
that provider and preserves its history identity. Once installed, update it
with the same `mash connectors update` command.

These flags apply to one run. To change the age limit for future indexing,
[change the history range in Settings](dashboard-settings.md#change-the-history-range)
or [edit the configuration file](configuration.md#choose-histories-and-an-age-limit).
For continuous updates, see [keep history up to date](synchronization.md).

### Copilot in VS Code remote windows

Index each kind of session on the machine that stores it:

- **Copilot Chat** sessions from a Remote-SSH, container or Codespaces window
  are stored on the computer running VS Code. Their project is the folder on
  the remote machine.
- **Copilot CLI** sessions started from the chat view of a remote window run on
  the remote machine and are stored in its `~/.copilot/session-state`.

If Copilot is still writing a session while Ragabond reads it, Ragabond keeps that
chat's previously indexed messages and reads the session again on the next
refresh.

## Enable semantic search

Search by meaning, also called semantic search, lets you ask a question even
when you do not remember the original wording. Use English for these queries.
Word and phrase search works without models and stays the default unless you
change it. For a chat in another language, see
[word search examples](search-languages.md).

### Install the models

```sh
mash models install
```

This downloads about 177 MB from `https://huggingface.co` into
`~/.mash/models`. Apple silicon and Windows also download the unquantized
embedding model for their GPU engines, about 90 MB more. Set `HF_ENDPOINT`
to use a Hugging Face mirror, or pass `--models-dir PATH` to use another
directory.

### Build search data

The service needs installed models to build vectors, and each searching client
needs its own model assets for query embeddings.

On a service without containers (the default on Linux and macOS), add one
line to the service's settings file, `~/.mash/service/.env`, then restart it
with `mash services stop` and `mash services start`:

```sh
MASH_EMBEDDINGS=local
```

`local` builds the vectors on this computer's processor from the models in
`~/.mash/models` (set `MASH_MODELS_DIR` for another directory). To have a
[remote embedding worker](configuration.md) build them instead, which is much
faster for a large history and is billed by that worker, use these lines; the
token is kept in that file, which only you can read:

```sh
MASH_EMBEDDINGS=remote
MASH_EMBEDDINGS_URL=https://your-worker.example/embed
MASH_EMBEDDING_TOKEN=the-worker-token
```

The first start after a change rebuilds the search data from your history
once; `MASH_EMBEDDINGS=off` returns to word search. A rebuild that stops part
way is not started again by itself, because a remote one is paid for. To ask
for it again, stop the service, delete
`~/.mash/service/native/data/server/search.applied` and start it.

In containers, `mash services start` mounts Ragabond's models directory into
the server read-only; on a shared server, set `MASH_MODELS_DIR` in the
stack's `.env`. The
[Compose maintenance guide](../deployment/compose/README.md#semantic-search)
shows the container settings.

Set the container service's `[views.build]` table in `server.toml` to enable
dense search.

```toml
[views.build]
representations = "lexical-and-dense"
```

Activate the changed recipe and replay the retained history using the service
maintenance command in that guide. The first pass prepares all retained
dialogue for search by meaning. Later ingestion reuses compatible vectors.
Check `mash status` and try the query below when the service reports ready.

### Try a question

```sh
mash search 'why did we choose a separate database' --intent related-discussion
```

### Use search by meaning by default

To use it in the dashboard and for searches that omit an intent, set `intent`
in your existing `[views.query]` table. Add the table if needed. Once the
search data is built, changing this default takes effect without reindexing.

```toml
[views.query]
intent = "related-discussion"
```

To run a word search even with that default, pass `--intent exact-mention`.

```sh
mash search 'auth_token' --intent exact-mention
```

If something fails, see [troubleshooting](troubleshooting.md).
