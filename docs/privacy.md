# Your history and privacy

## What stays on your machine

Your agents keep their original history files. Mash reads the histories you
choose and uploads them to your authenticated service, which you can run on
the same computer or a private server. PostgreSQL retains a canonical copy,
including sensitive text. The [public demo](https://getmash.io/demo/) uses
sample chats and has no access to your history.

The Compose setup binds Mash to loopback by default and authenticates clients
with machine tokens. The local dashboard accepts requests from programs on
the same computer. To open it from another device, use the
[dashboard with sign-in](dashboard-access.md).

An agent that keeps history in a SQLite database, such as OpenCode, may gain
`-wal` and `-shm` files beside that database when Mash reads it. SQLite
creates them for any reader; the database's contents are unchanged.

## Choose agent access

You can search your chats in the local dashboard or terminal without
connecting an agent. Choose which histories Mash reads separately from which
agents you want to connect.

- **During setup**, leave all agents unchecked to skip new connections.
  Existing Mash tools and plugins stay in place.
  [Set up without connecting agents](installation.md#skip-agent-connections).
- **To remove an existing integration**, remove the Mash tools and disable or
  remove the Mash plugin, then restart the agent. This includes plugins you
  installed separately. [Remove an agent connection](agents.md#disconnect-an-agent).
- **To stop indexing a source**, [change which histories Mash reads](dashboard-settings.md#choose-which-histories-mash-reads).
  Existing connections stay in place, and the chats Mash already indexed stay
  searchable. [Remove a chat from Mash](#remove-a-chat).

When you connect an agent during Mash setup, Mash registers its tools and
tries to install its plugin. [What the connection installs](agents.md#what-the-connection-installs).

## When history can leave your machine

| How you use Mash | What can be read or sent |
| --- | --- |
| Dashboard or terminal search | Mash sends the request to your service and shows the returned history. A service on another computer receives the query. |
| Connected agent tools (MCP) | An agent can search indexed chats and read matching messages with their surrounding conversation. The agent can send what it reads to its model provider. |
| Mash plugin with hooks enabled | The plugin can give an agent recent chat details and saved memories at session start, and add chat excerpts when the agent reads a related file. Memories about a repository, and personal ones, come from every machine that shares your Mash service, so one saved on your laptop can reach an agent on your desktop. These hints can reach its model provider even without an MCP connection. [What happens automatically and how to turn it off](plugin.md#what-happens-without-asking). |
| Indexing and multiple machines | Mash uploads selected chats and retained attachments to your server. Any computer with a token for the same group can read them. Stop future uploads by changing provider selections and stopping any watcher or catch-up indexing. Retained history remains until explicitly removed. [Review what you will upload](shared-index.md#before-sharing). |
| Mashy in the dashboard | If you enable Mashy, it sends your questions, selected passages, and the chat text and memories it reads, through your Mash service, to the [model service you configure](configuration.md#the-dashboard-assistant). With Mashy on, opening an unwritten month on [Your month](insights.md#your-month) has Mashy write it: that sends the month's measured facts, chat titles, first prompts, a bounded sample of its messages and what up to ten lookups read, credentials masked. [Turn Mashy off](mashy.md#turn-mashy-off). |
| Annotation in the Mash service | Only when you press **Annotate**, or **Summarize** on a chat, and confirm its estimate, or, with [background annotation](insights.md#background-annotation) switched on and its estimate approved, for chats that have gone quiet, within its daily and monthly limits and never for projects, agents or chats you left out: for each chapter, its dialogue within the chapter's budget (never tool calls or their output), credentials masked, then the chapters' notes with the chat's last ten messages of dialogue, masked the same way, to the model service the [service is set up with](insights.md#annotate-chats). The notes stay in your history database, are deleted when you forget the chat and are never exported. |
| Friction decisions in Your month | Only if you add [`[decisions]`](configuration.md#friction-decisions): when Mashy writes a month, Mash sends the opening of each prompt you typed in a chat you began, with the end of the agent's message before it, credentials masked, to the decision service you configure (TypeSafe), to judge whether you pushed back on the agent. Each prompt is sent once: writing a month again sends only its new or changed prompts. Remove the table to stop it. |

- **A remote embedding worker** receives prepared searchable text, which may
  contain sensitive history. Indexing embeddings run on the service by default, and
  query embeddings always stay local. [Embedding inference](configuration.md#embedding-inference).
- **A remote reranking worker** receives each query and the excerpts being
  ranked. Reranking stays local unless you opt in. [Remote reranking](configuration.md#remote-reranking).
- **Memory backfill** sends selected existing chats to the provider of the
  signed-in agent you choose. Mash asks before doing this during setup.
  [How memory backfill works](records.md#backfill-earlier-memory).

## Where Mash stores data

PostgreSQL on the service host holds canonical history and saved memories.
Qdrant stores derived search data, including searchable dialogue. Compose
keeps both on persistent disk volumes, with a separate volume for service
configuration and machine enrollment. [Service storage](local-search.md#where-history-is-stored)

Each client keeps configuration, credentials and a durable pending-upload
queue under its Mash directory. Unacknowledged payloads can contain history
and remain available for retry. Acknowledged source checkpoints track what
was accepted. [See what uninstall removes](uninstall.md)

## The Insights runtime

The Insights runtime is the Python program that draws charts and runs the
numerical analysis behind themes, clusters, the project timeline and chart
export. It is off until you run `mash insights install`, on every kind of
service, and `mash insights uninstall` turns it off again.
[What needs the runtime](insights.md#where-insights-runs)

- **Where it runs:** on the computer that runs the Mash service, never on a
  third-party service. Without containers it is a program of your user that
  listens on 127.0.0.1 and answers only requests carrying a token that only
  the Mash server holds. In containers it is a container on the stack's
  internal network, with no published port and no route to the internet.
- **What it reads:** only what the Mash server passes it for one request,
  such as the rows of a query, a bounded selection of dialogue or the
  embeddings your computer sent. It holds no database credentials and does
  not read PostgreSQL or Qdrant itself.
- **What it keeps:** saved reports and their results, one set for each group,
  in `~/.mash/service/native/data/insights` or the `insights` volume, and for
  each month opened in Your month its written reflection and its measured
  facts, which include chat titles, first prompts and a sample of messages.
  Reports can contain history excerpts. Uninstalling the runtime keeps them.
- **What it sends:** nothing leaves the service. Analysis needs no model key
  and downloads nothing; installing it downloads Python and the analysis
  libraries, or the runtime's container image, once.

## The usage log

Mash keeps two logs of how it is used, and neither holds message text:

| | Usage log on this computer | [The service's log of history reads](#the-services-log-of-history-reads) |
| --- | --- | --- |
| Records | Every command and tool call made on this computer, including ones that failed before reaching the service, and each search's final ranking with its scores. | The history reads the service answered, from every machine connected to it, and its analytics requests by measure, relation and period, never their text. |
| Kept in | `usage.sqlite3` on this computer; it never leaves it. | The service's history database, beside your history. |
| Read with | Any SQLite tool. | `mash query --sql`, through the `usage` and `usage_results` views. |
| Kept for | 90 days. | 90 days. |
| `mash forget` | Deletes this computer's calls that named the chat or memory. | Deletes every machine's events that named it. |

Mash keeps a log of every command and tool call in `usage.sqlite3`, beside
the configuration (by default `~/.mash/usage.sqlite3`), covering searches, reads, memory
lookups and actions from the terminal, connected agents and the dashboard.
Each row holds the call's arguments as given, such as search text, paths and
chat IDs, and references to what it returned, but not the returned text. It
also holds this machine's name, the calling agent's ID for its session, and
what Mash measured while answering: how a search was run, how long each stage
took, each result's scores, and the size of the index at that moment.
Recognizable credentials are masked, and join strings and keys are never
stored. The log is readable only by you and never leaves this machine. It is
a plain SQLite file you can query yourself.
[Query the usage log](cli.md#usage-log)

- **How long:** 90 days. Mash deletes older calls as it records new ones; to
  keep more or less, [set `retention_days`](configuration.md#usage-log).
- **Forgetting:** `mash forget CHAT_ID`, from the terminal or an agent, deletes
  every call in this computer's log that named the chat: a search or listing
  that returned it or one of its messages, a call whose arguments give its ID,
  and every call Claude Code or Codex made from that chat. Forgetting a memory
  deletes every call that named it. The forget's own row records the ID as
  `[FORGOTTEN]`. Other computers' logs keep their calls that named the chat
  until they age out or are cleared there, and so do calls recorded before
  this version that returned only its messages, and calls that named a memory
  the forget deleted because it cited the chat.
- Stop recording with `mash usage off`, and start again with `mash usage on`.
  Setting `MASH_USAGE=0` in the environment also turns it off.
- Delete everything recorded with `mash usage clear`. It asks first; pass
  `--yes` in a script. It also clears the service's log below.

### Compare service candidates with the final ranking

The two logs share a random `call_id`. It identifies one local call without
containing chat text, a machine name or credentials. Mash sends that ID with
the call's service requests; the local log itself stays on this computer.
You or a script can read both logs and match their non-null `call_id` values.
The service never opens your local SQLite file or performs that join.

Read the service's search candidates through Mash:

```sh
mash query --sql 'SELECT u.call_id,u.node,u.id AS usage_id,r.node AS result_node,r.chat_id,r.message_id,r.rank,r.via
FROM usage u JOIN usage_results r ON (r.usage_source_id,r.usage_id)=(u.source_id,u.id)
WHERE u.operation = '\''search'\'' AND u.call_id IS NOT NULL
ORDER BY u.occurred_at DESC,r.position LIMIT 100'
```

On the computer that made the call, read the final ranking and scores:

```sh
sqlite3 -header -csv ~/.mash/usage.sqlite3 'SELECT c.call_id,c.node,r.node AS result_node,r.id,r.position,r.score,r.fusion_score,r.rerank_score
FROM calls c JOIN call_results r ON r.call_id=c.id
WHERE c.call_id IS NOT NULL ORDER BY c.id DESC,r.position LIMIT 100;'
```

Here `call_results.call_id` is the local numeric row reference; `calls.call_id`
is the shared text ID. Match that text ID first, then the result's machine and
chat ID to compare positions. A local call can make several service reads,
so several service events can share an ID. Older rows and older clients have
no shared ID; failures before a request, disabled recording, retention and
dropped log entries can also leave a call on only one side. Each log bounds
the results it keeps, so these rows are diagnostic evidence, not a complete
record of every candidate or proof that an agent used a result.

### The service's log of history reads

The Mash service keeps its own log of the history reads it answers: each
search, view, page of a chat, chat list and memory list, lookup or recall,
from any program and any machine connected to it, including older Mash
releases. Each event holds when it happened, which machine asked, the kind of
program (`mcp`, `cli`, `dashboard`, `raycast`, `desktop`, or `hook` for the
Mash plugin's own hooks reading for an agent unasked), the program's
name and version where it says (such as the agent an MCP client announces),
the calling agent's ID for the chat it asked from where the agent gives one
(Claude Code and Codex do), the search words and other parameters, whether it
succeeded, how long it took, and up to 50 references to the chats, messages
and memories the answer named. A question asked of Mash Insights (a report's
own question, Mashy's or `ask_history` from an agent) is logged once
answered by the shape of its plan, never its words: the kind of each step
and how much it found, how long it took, the model tokens and cost, and the
chats its answer cites. When you mark an answer wrong, that question's words
and plan are kept in the same log, for testing how Mash answers. A search's references are the candidates the
service returned, before your computer ranks them. Never stored: message
text, search vectors, or anything sent anywhere else.

- **Where it lives:** in the service's history database, beside your history
  but not part of it. `mash export` does not include it, search does not read
  it, and it is never sent beyond the service.
- **Who can read it:** your machines, through
  [read-only SQL](insights.md) on the `usage` and `usage_results` views, scoped
  like history: a machine sees its group's machines only. The same log counts
  how often each saved memory is read: the `memory_reads` and `memory_misses`
  views, which hold no search words, and the `reads` a memory lookup can
  include. Search words are
  sensitive, like your history: recognizable credentials are masked before
  they are kept.
- **How long:** 90 days. Older events are deleted every hour.
- **Forgetting:** `mash forget CHAT_ID` deletes every event that named the
  chat, from every machine in the group, and every event made from that chat
  by its agent; forgetting a memory deletes every event that named it. An event's search words are kept with the events that
  did not name the chat; `mash usage clear` removes them all.
- **Turn it off or change how long it keeps:** in the service's configuration,
  `[usage]` takes `record = false` and `retention_days = 1` to `3650`.

### The history database's statement statistics

The service's PostgreSQL keeps statistics on the statements it runs
(`pg_stat_statements`), to find what makes the service slow: for each kind of
statement, how often it ran and how long it took, with its text. PostgreSQL
replaces the values in that text with `$1`, `$2` and so on, and Mash passes
history as parameters, never in its own SQL; an analytical query written by
hand keeps its column and table names, though, so the text counts as history.

- **Who can read it:** only the operator of the service, with
  `mash-server --top-statements`, which reads it with the service's own
  database credential. No route serves it, and the restricted login that runs
  [read-only SQL](insights.md) cannot reach it.
- **Forgetting:** `mash forget`, forgetting a memory, removing a machine and
  `mash usage clear` reset all of it.

## Try a small local setup

[Try a sample chat search](https://getmash.io/demo/#/search?q=invoice+exports+queue)
in the demo first. For a fresh setup with one of your own histories:

1. Start the [Compose service](local-search.md) on your computer, configure
   its connection, and install the client. Open `mash dash` in your browser.
2. If you see the review first, choose **Customize setup**. Keep only the
   history for one agent you used in the past week, then choose **Next**.
3. Choose **another number of days** and enter **7** to select history
   updated in the past seven days. Mash checks the conversation's recorded
   activity when available, or when the history file last changed.
   The conversations it indexes can contain older messages.
   Choose **Next**, turn off any selected agent connections, and continue to
   the review.
4. Check the service address, selected history and **no agents** choice.
   Choose **Set up and index**. When indexing finishes, open
   **chats** and search for a word from that conversation.

You can widen the range or connect an agent later.
[Dashboard setup](dashboard.md#set-up-mash-from-the-dashboard)

If you decide to stop, run `mash uninstall` to preview removal. When you
confirm, Mash removes the client resources listed in its plan. Manage Compose
containers and retained service history separately. [See what uninstall removes](uninstall.md)

## Shorten the history range

The range applies to future indexing. If you change it from 90 days to 7, a
chat last updated 30 days ago that Mash already indexed stays searchable,
even after another index run. A recently updated chat can still contain older
messages. [Change the history range](dashboard-settings.md#change-the-history-range)
or [remove a chat from Mash](#remove-a-chat).

## Sensitive information

Mash masks recognizable credentials in results and outgoing history by
default. Review anything you intend to share because masking can miss secrets.

Canonical history and portable backups can still contain credentials. Store
backups privately, just as you would the original conversations.

Text enclosed in `<private>…</private>` within a single message is omitted
from Mash's stored message text. Both tags must be present. This does not
remove text from the agent's own files or hide content inside attachments.

## Remove a chat

Find its `chat_id` with `mash list-chats` or `mash search`, then run:

```sh
mash forget CHAT_ID
```

Mash removes the owning machine's retained chat and its associated memory
evidence, then updates search data. It also deletes every written
[Your month](insights.md#your-month) reflection whose month held the chat, and
every month's kept facts, on the service and on a computer with its own
Insights runtime, every event in the service's
[log of history reads](#the-services-log-of-history-reads) that named the chat,
and every call in this computer's [usage log](#the-usage-log) that named it, and the
summary and chapter names Mashy wrote for it. It also resets the service's
[statement statistics](#the-history-databases-statement-statistics). A persistent deletion record
prevents subsequent indexing from restoring that chat. Check the command's result
for any pending search cleanup.

The agent's original files, earlier backups and independently ingested
copies on other machines remain available. Make
[a backup](backup.md#make-a-portable-backup) first if you may need the chat later.
