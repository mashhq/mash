# Use the dashboard

Try a [search for invoice exports](https://ragabond.ai/demo/#/search?q=invoice+exports+queue)
in the browser demo. Open a result to see the original conversation. You can
also [open a saved decision](https://ragabond.ai/demo/#/record/record-sign-in-tokens?node=laptop)
and select **open the message** to see where it came from. The demo matches
exact words and phrases in sample chats.

![The dashboard overview: the chat to pick up where you left off, counts of chats, memories, machines and agents, then recent chats beside the memories waiting for confirmation](../assets/screenshots/overview.webp)

- [Find and read a chat](#find-and-read-a-chat)
- [Save a transcript](#save-a-transcript)
- [Ask Bondito about your chats](bondito.md)
- [Explore activity and save analytical reports](insights.md)
- [Find recurring themes and related conversations](themes.md)
- [Open the dashboard on another device](dashboard-access.md)

Prebuilt Ragabond releases include the dashboard. If you compile Ragabond yourself,
[build with the dashboard](install-methods.md#include-the-web-dashboard).
After [installing Ragabond](installation.md), start it in a terminal.

```sh
mash dash
```

Open the address it prints, usually **[http://127.0.0.1:8790](http://127.0.0.1:8790)**,
in your browser. Once Ragabond is set up, the overview shows your latest chats and
memories. Leave the terminal running. Ctrl-C stops the dashboard. If the page fails to load,
[check dashboard startup](troubleshooting.md#the-dashboard-doesnt-open).

If startup output appears as JSON, the `dashboard` field contains the URL.
Ragabond uses that format on stderr when it is redirected to a file or pipe, and
older releases show it in the terminal too.

With the [plugin](plugin.md) installed, `/mash:dashboard` in Claude Code, or
asking your agent to open the Ragabond dashboard, does both steps for you.

The default local dashboard opens without a sign-in. Read [Keep access private](dashboard-access.md#keep-access-private)
before changing its listening address.

On the **Agents** page, open **History connectors on this machine** to see
each reader's configured folders and its last scan. A failed scan shows the
error. The last successful source read stays visible when a later scan finds
nothing new. Use `mash status` for the same information in the terminal.
Use the connector switch to stop reading new history or resume indexing.
**Restart** replaces that reader's process on the next watcher pass.
These controls keep history already indexed. From the terminal, use
`mash connectors enable ID`, `mash connectors disable ID`, or
`mash connectors restart ID`.
Installed signed connectors also show their package revision and publisher key
fingerprint. For a dashboard install, place the signed package in a folder named
for its connector ID under `connector-inbox`, next to this machine's
`config.toml`. Include the publisher's trusted public key as `publisher.pub`.
For a new custom connector, include `source-folders.toml` with a `roots` array
of absolute history folders. Shipped readers take their folders from the node
configuration. Use **Check again** on **Agents**, review the signed revision,
publisher fingerprint, and folders under **Staged connector packages**, then
choose **Install** or **Update**. Updates use the already pinned key and
configured folders. [Install from the terminal](indexing.md#install-a-signed-history-connector).

## Set up Ragabond from the dashboard

You can do first-run setup in the browser instead of running `mash init` in a
terminal. Start `mash dash` and open the dashboard: on a machine with no
configuration it opens on setup by itself, as a screen of its own without the
rail or search. **Skip to the dashboard** leaves it. Later, open **settings**
to return to setup and [connect an agent without indexing again](agents.md#connect-claude-code-codex-or-copilot).

Review the histories Ragabond found, the history range, and the installed agents it
can connect so they can search. **Show history folders** lists the paths.
By default, Ragabond reads history files or sessions updated in the last 90 days
on this machine. Those can include older messages. Choose **Set up and index**
to accept the review, or **Customize setup** to change the histories, range,
or agent connections before confirming.
To search on your own, check that **connect Ragabond to** says **no agents**.
To let an agent make requests, open **Choose agents to connect** and select
the agents you want, or use the agent screen under **Customize setup**.
If your version starts with agents selected, choose **Skip agent connections**
or turn the selections off on the agent screen. If it starts on the history
choices, use **Next** to reach that screen and the review.

Skipping connections applies to this setup. For an agent you connected before
or a plugin you installed separately, see
[Choose what your agents can access](privacy.md#choose-agent-access).

Nothing changes until you choose **Set up and index** or **Set up without
indexing** on the review. Ragabond then writes its configuration file, has each
chosen agent's own command-line tool connect it, and starts indexing in the
background if you asked for it. The page shows what was written, which files
each agent's tool edited and the commands that undo it. It follows the first
index until your chats appear.

- Indexing needs the search service. If it is stopped, start it using the
  method you installed it with. If Ragabond shows a connection problem, check the
  reason and [fix the search service](troubleshooting.md#qdrant-connection-failed).
  Then choose **Check search service again**. You can choose **Set up without
  indexing** to save your settings first. After the check passes, the saved
  setup screen shows the command to index your chats.
- To search by meaning, [set up the models and build search data](indexing.md#enable-semantic-search).
  You can then [choose meaning for a search](#choose-a-search-mode).
- Going through setup again on a machine that is already set up rewrites the
  configuration with your answers and keeps the previous file beside it.
- Sharing with other machines, memory backfill and history kept in other
  locations are not offered here: use `mash init` or edit the configuration
  file.
- A dashboard that other machines can reach runs setup only when it was
  started with a services configuration, like the settings page.

## The rail

The left rail is the way around. On a phone it opens from the menu button.

- **overview:** one line each for agents, services, the watcher, search and
  machines, with a card under a line only for something to do and its one
  fix; then your latest chats and memories, and each machine and agent with
  its chat count. Each line opens the page holding that part's details.
- **chats:** every chat, newest first, with a search box. **viewing history**
  lists chats you opened in this browser session; each reopens where you left
  it.
- **agents** and **machines:** one page each, with its recent chats and how
  they break down by the other two.
- **projects:** one row per project, with its chats, memories, machines and
  when it was last active. A project is a repository, or a folder without
  one: its chats under an earlier address of a renamed repository, in its Git
  worktrees and in folders joined to it are counted together, under the name
  you gave it or its repository's name. Folders in no project wait in one
  line at the end. A project's page shows a few of its chats and memories,
  each leading to the full filtered list, its chats by week, and what it is
  also known as. See [Organise projects](#organise-projects).
- **memory:** saved decisions, preferences and notes.
- **graph:** the links Ragabond keeps between projects, chats, topics, choices,
  files and memories, grown from one of them a step at a time. See
  [Explore links](#explore-links).
- **services:** process and database checks, agent setup, and explicitly
  configured service controls for the computer running the dashboard.
  See [services](services.md).
- **tool explorer:** every tool your agents can call on Ragabond, with its
  parameters. Run a read-only tool to see the reply as an agent receives it.
  Tools that change data are listed but cannot be run here.
- **settings:** check whether search is ready, choose which histories Ragabond
  reads, and control privacy and Bondito on this machine.
  [Change dashboard settings](dashboard-settings.md).

### Choose whose history you see

The machine selector chooses whose retained history the overview, chats,
search, memory, projects and agents show. Select **All machines** for your
authorized group or a machine to focus on its history. Every selection reads
the same Ragabond service. A machine can be asleep while its retained chats
remain available.

Each page names the choice under its title. The desktop app's menu-bar panel
follows the same choice. Services and Machines always
show every machine. The choice is remembered in this browser and added to the
page's address, so a link you share opens the same view.

### See which machines are running

A dot beside each machine's name says how it is doing; point at the dot to
see why.

- **Green:** the machine is running. Either this dashboard's health check
  found it healthy, or its Ragabond checked in with the service in the last
  three minutes. Each machine's watcher checks in every minute.
- **Amber:** something needs attention, such as a stopped service, or a
  older retained history from a machine that does not check in.
- **Red:** a service failed.
- **Hollow ring:** nothing recent was heard from it. The machine may be asleep
  or switched off, or its Ragabond may be older than the version that checks in.

The machines page also shows each machine's system: macOS, Linux or Windows.

### Pin and hide projects

On the **projects** page, select the pin on a project to keep it at the top
of the page and of the rail's project list, or the eye to hide it from both
and from the project lists on agent and machine pages. A hidden project's
chats stay in search and in every chat list. A button beside the filters
says how many projects are hidden and brings them back into view, so you can
show one again. Select the pin or the eye again to undo either choice.

The dashboard saves these choices, so they are the same in every browser you
open it in. They can be changed on the machine running the dashboard, or on
a dashboard set up to manage services.

### Organise projects

Every change here is a link or a move, and none rewrites a chat. On a
project's page:

- **Rename or restyle** gives it a name, a colour and a topic icon. They
  show on its tile in the content; the rail's project marks stay plain.
- **Merge** joins another project to this one: its addresses and folders
  count here, and agents in either share memory. Detaching it undoes this.
- **Detach**, on the page or beside a row of **Also known as**, makes an
  address or a folder stand alone again. Nothing is deleted. An earlier
  address Ragabond joined by itself is not joined again.
- **Move memories** sends the project's memories, or one kind of them, to
  another project or to no project. Ragabond shows what would move first, and
  moves only what that preview named; moving them back undoes it.

On the projects page, open the line of folders in no project and select
**Add to a project** beside one to join it to a project.

Changes are made on the machine running the dashboard, or on a dashboard set
up to manage services. If someone changed the projects after the page was
loaded, the change is refused: reload the page and make it again.

<span id="check-if-local-search-is-ready"></span>

### Check if search is ready

Open **settings** and look at the search status at the top. The message counts
under **storage** describe retained service history. Search needs a reachable
Ragabond service and Qdrant data certified against that history.

If Ragabond cannot use the service, [check what went wrong](troubleshooting.md#qdrant-connection-failed)
before indexing again. Word search works without models. Install models only
if you want to [search by meaning](indexing.md#enable-semantic-search).

## Find and read a chat

Open **chats**, type a word you remember into **Search your history**, and
press Enter. Open a result to jump to the matching message in its chat.
Without a query, the page lists your chats. Narrow either list with the chips
for agent, machine, project and date. A changed chip has a dashed border until
you choose **Apply filters**. Applied filters appear as tags in the search box.
Choose a tag to remove it.

![Searching for “checkout” finds a saved memory and chats from two agents, with the matching words highlighted and the selected chat previewed beside them](../assets/screenshots/search.webp)

Saved memory that holds every word of your search is listed first, under
**From memory**, as results of its own: the best three matches, each with the
message it quotes, the chat, agent and machine that message came from, and a
line saying where your words matched (the statement, the reason or a quoted
message). **Open the message** goes to the quoted message; the statement opens
the memory. Use **All**, **Chats** and **Memory** above the results to show
both, or only one. A chat that a memory was saved from says so under its row,
for example **Saved as a decision**, which opens that memory.

If a filtered search comes back empty, choose **Clear filters** to try the
same query across your chats. If your dashboard opens the chat list, submit
the query again. Choose **Browse chats** to open the chat list with the
current filters. Use your browser's Back button to return to the search.
Choose **Check for updates** at the foot of the rail after refreshing the index. If you still can’t find
what you’re looking for, [check for a missing chat](find-missing-chat.md).

A transcript shows your messages on the right and the agent's replies on the
left. Runs of tool calls and reasoning are folded into one line; open it to see
each step and its output. The side panel lists your prompts on the current
page, the [subagents](#subagent-chats) the chat started, other chats from the
same project and memory saved from this chat.

In a long chat the side panel also lists **Where it moved on**: the places the
conversation turned to something new, or picked up after four hours or more
away. Each shows when it started, in your home time zone, and how long it ran,
for example **Dec 9, 14:20 · 12 turns**, with the request that opened it quoted
beneath. Choose one to jump to its first message; the one you are reading is
marked. A chat that is one long agent run is divided by the agent's messages
instead, as **Part 2 · 14 messages**. The list is not a complete outline: Ragabond
finds these places from pauses and from the search index's vectors, without a
model, and catches about half of the places a careful reader would mark.
Chats of fewer than twelve turns have none. Until a chat's search vectors are
indexed, only long pauses divide it.

Where the Ragabond service [annotates chats](insights.md#annotate-chats),
**Summarize** beside the list names the chapters. It shows what annotating
that one chat would send and cost, and only your confirmation starts the run:
the service notes each chapter and writes the chat's notes, a one-paragraph
summary of the chat, shown above the list (collapse it with **Summary**), and
a short title and one line for each chapter, which head its entry with its
place beneath. Any annotation run that covers the chat names its chapters
too, and when the run ends the list shows them. A title only ever comes from
a model that read the chapter. Later visits show what was written at once.
When the chat grows, the summary and the names of chapters that changed go
away until the chat is annotated again. Without annotation, Summarize isn't
offered. [Summarize a chat](bondito.md#summarize-a-chat)

**In this chat**, below the chapters, sums up in one line the pull requests,
issues, commits and files the chat touched, for example
**Opened #214 · committed 8c41d07 · edited checkout.spec.ts**. Open it to see
each by kind with how the chat touched it: opened, committed, edited, read or
mentioned. Choose one of those words to open the message that shows it,
marked in the transcript, or the item's name to open its page: every chat on
any of your machines that touched it, oldest first, with its agent, machine,
project and how it related. Each row opens at that chat's message. A file's
page opened from a chat shows that chat's repository; **every repository**
widens it to the same path elsewhere. A pull request's or issue's page links
to it on GitHub. Ragabond finds these only in exact shapes, as
[finding chats by a pull request, issue, commit or file](search.md#find-chats-by-a-pull-request-issue-commit-or-file)
describes, so a chat that touched something without naming it so isn't
listed. A chat that named none shows nothing.

**Recalled in this chat**, below that, lists the memories the chat's
agent had from Ragabond: **Given at the start** for those Ragabond's plugin gave it
when the session began or when it read a file, **Asked for** for those it
recalled, listed or looked up itself, and **Given at the start, then asked
for** for both. It answers "what did the agent know here?", and includes
memories saved on your other machines. Choose one to open it. The list comes
from the service's [usage log](privacy.md), so it covers only reads since
the oldest one the log holds, and says that date when the log began after
the chat did. A chat that recalled nothing, or one on a server that keeps no
usage log, shows no list. Forgotten memories never appear, and forgetting
the chat removes its reads.

A search result from a chat whose chapters were read recently says under its
passage which chapter the passage is in, for example
**Dec 9, 14:20 · chapter 3 of 8**, or by its name once Bondito has named it.
Search doesn't work chapters out itself, so most results show none.

Pictures attached to a message show as thumbnails under it; select one to see
it full size. Other attached files download from a card, and a file Ragabond did
not keep a copy of shows a card saying why.

Hover over a message to see its copy actions. On a phone they appear below the
message. Choose **Copy link to message** beside **Copy message** to paste a link
to the exact message into a note or handoff. Only the URL goes to your clipboard.
The link works while the message is indexed and the reader can reach that
dashboard. A local link works on the computer running the dashboard, and a
[private remote dashboard](dashboard-access.md)
still requires sign-in.

Use **Open in Codex**, **Open in Claude** or **Open in Copilot** (on a Mac or
Windows PC, for this computer's chats), **Copy resume command** or **Copy
session ID** to
[reopen an original session](pick-up-work.md#reopen-the-original-session),
or [pick up the work in a new session](pick-up-work.md#ask-an-agent-for-a-recap).

A memory's page says how often agents asked for it: **Asked for 14 times, last
on Dec 9, 2026, by Claude Code and Codex**, with how often Ragabond's plugin showed
it to an agent unasked, or **Never asked for since** the date of the oldest
read the service's [usage log](privacy.md) holds. The counts cover only what
that log holds. On a server that keeps none (`[usage] record = false`) the
page says that Ragabond is not keeping a usage log, which is different from a
memory nobody asked for. [Insights → Memory](insights.md#see-what-memory-holds-and-whether-agents-use-it)
shows the same for all your memory.

Chat and memory views are read-only, with one exception: your
[review of a memory that needs you](#memory-that-needs-you).

### Memory that needs you

When memories wait for a decision of yours, the **Memory** row in the sidebar
shows how many, and the Memory page says so in one line with a link to
**Needs you**. That page groups them by why they wait: a conflict between two
memories, an unconfirmed reading, a source that changed, or a memory no agent
has asked for in 90 days. Each shows its statement, the words it rests on, the
agent and machine that saved it, and when.

Settle each one with its buttons:

- **Keep** an unconfirmed memory, or one not asked for in 90 days.
- **Withdraw** a memory that no longer holds. Ragabond asks first, because agents
  stop seeing it.
- **This one holds** on one memory of a conflict withdraws the other, after
  asking. **Both hold** keeps both and stops reporting the pair.

The item leaves the list, the page says what was done, and the memory's own
page shows it, for example **Kept on Dec 11 from the dashboard**. Your choice
is a [review](records.md#what-needs-you): it is kept beside the memory and
never changes its words or the messages it cites. It applies to the memory
as the page showed it. If the memory or the list changed in the meantime,
nothing is saved and the page shows the current list. If Ragabond does not
answer, the page says **Not changed. Try again**, and pressing the button
again cannot record the decision twice.

**Review with my agent** stays on every item. It copies a
`/mash:review-memory` prompt for an agent with the Ragabond plugin, for a memory
that needs new wording or a new source rather than a decision. **Forget** is
always such a prompt (`/mash:forget`): removing a memory deletes it for good,
so the agent shows it and asks.

The buttons appear on the computer running the dashboard. A
[dashboard other devices can reach](dashboard-access.md) takes reviews only
when [service access is enabled](services.md#enable-service-access), like
[settings](dashboard-settings.md#if-settings-are-read-only); otherwise each
item offers the prompt alone. With nothing waiting, the sidebar and the Memory
page show nothing and the queue is a single line.
[What each reason means](records.md#what-needs-you)

### Subagent chats

Claude Code, Codex and Cursor can start a subagent: a separate chat for part
of a task. The chat list keeps each subagent with the chat that started it, so
a parent shows a pill such as **5 subagents**, and the count under the filters
says how many subagent chats were folded in. To list them as rows of their
own, choose **subagents: folded** and then **Show in the list too**.

A parent chat's side panel lists its subagents with their task, role, age and
whether the agent recorded them as done. Where the transcript holds the call
that started one, a **Started a subagent** line opens it. A subagent's page is
titled with its task and links back to the chat that started it; one whose
parent is not indexed here says it is a subagent of a chat not on this machine.
Search leaves subagent chats out. To include their matches, labelled with
their parent, choose **subagents: hidden** and then **Include matches in
subagent chats**. Each machine publishes which of its chats are subagents,
so this covers other machines' chats too; a chat its machine has not
published again since upgrading to this release stays in either way.

### See where a chat spent its time

Choose **Trace** under a chat's title to see where the session's time went.
The strip at the top splits the time from the first to the last message into
measured tool runtime, estimated tool time, the rest of the turns and the
waits between turns. It says what share of the time in turns is measured, what
share is estimated, and how many tool calls have neither.

Below it, each turn has a bar for how long it lasted and a row for each tool
call, placed where it ran within the turn. Three or more calls of one tool in
a row fold into one row marked **× 3 in a row**; open it to see each call. A
turn that continues from an earlier point in the chat, because you went back
and asked again, is marked **Branch**. A call that started a
[subagent](#subagent-chats) links to that subagent's own trace.

Only some agents record how long a tool ran. A recorded runtime is a solid
bar and counts as measured. For agents that record none, such as Claude Code,
Ragabond estimates the time from the message that made the call to the message
carrying its result. An estimate is a hatched bar labelled **up to 12s est.**
and is an upper bound, never a measurement: it can include a permission prompt
or the wait behind other calls made in the same message. Estimates are totalled
apart from measured runtime everywhere, including in a folded row of repeated
calls, and estimates that overlap within a turn count once and never for more
than the turn has left. A call with neither says **unknown** and gets a dashed
mark where it started, never a bar; its time counts with the rest of the turn.

Choose a turn or a tool call to open the transcript at that message, or
**Chat** to return to where you were reading. The trace reads the figures the
**Insights** usage charts add up; if Insights is unavailable on your Ragabond
server, the trace page says so and the transcript still opens.

### Sessions run over SSH

The Claude desktop app keeps a copy of each session it runs over SSH on the
computer you run the app on. When the remote machine shares its history too,
the dashboard lists the session once, from the machine it ran on. A copy whose
original is not in the index stays listed, marked **ran over SSH**.

### Choose a search mode

After submitting a search, look for **search: default** beside the filters.
The label shows **default (words)** or **default (meaning)** once results
come back. Open the menu to choose **words** or **meaning**, then select
**Apply filters** to run the query again.
The **words** mode matches terms from the chat, including
[words from chats in other languages](search-languages.md). The **meaning** mode uses the
[optional models](indexing.md#enable-semantic-search) and takes English
queries. The choice follows the result pages for this query. A different
query starts with [the configured default](configuration.md#search-defaults).
If your dashboard does not show the menu, choose the mode with
[`mash search --intent`](search.md).

## Inspect conversation records

Open **memory** in the rail. Switch between decisions, preferences and notes
with the chips at the top, search statements with **find a statement**, and filter
with the status, review and agent chips. Whose memories are listed follows the
[viewing switcher](#choose-whose-history-you-see). Choose **Apply filters** to
run the search and **Next page** to continue.

Each memory leads with a topic icon on a small tile: what it is about, picked
by the agent that saved it or [matched by Ragabond](records.md#save-a-conclusion).
The tile's colour is the memory's kind, butter for a decision and blue for a
preference, with notes left neutral; it never says whether the memory is
confirmed, stale or in conflict, which stay as labels under the statement. A
replaced or withdrawn memory's tile is dimmed. The same tile leads a memory in
**Needs you**, under **From memory** in search and on the record's own page.

To see what held on an earlier day, choose a month's end under **as it stands
today**. The list then shows the memory in force on that day, including
memory replaced or withdrawn since, each with the statement it has now.

Open a record to read its revision history, quoted supporting messages and
related records. Under the statement, **Since Mar 4** says from when it
holds; a replaced or withdrawn record shows both ends, such as **Mar 4 to
Nov 18, 2026**. The days are those of
[Insights' home time zone](configuration.md#insights-home-time-zone). **open the message** under a quote opens the cited chat
message. In a transcript, **memory from this chat** lists records that cite
the chat in any retained revision, and a quoted message shows **Saved as**
beneath it.

Lists include candidates and retired records. Check the status, expiry dates,
evidence warnings and declared conflicts before relying on a record. Reading
never confirms or changes one; ask your agent to make changes through Ragabond's
[record tools](records.md). A record's source link identifies its owning machine
and reports an error if that retained source is unavailable.

## Explore links

Open **graph** in the rail, or choose **Links** under a chat's title or
**Explore links** on a memory, project, pull request, issue, commit or file.
Type in the box to find a starting point: a project, a chat's title, a topic,
a subject you made choices about, a file path, a pull request or a memory.

The graph starts with that one thing and its direct links:

- a chat's project, the files, pull requests, issues and commits it made,
  edited, read or mentioned, its topics and the subjects of its choices, and
  the memories that cite it;
- a project's chats, a topic's chats and the broader topic it sits in, a
  subject's chats, a file's chats, a memory's chats and the memories it
  supersedes, supports or contradicts.

Select a node to light up its links and list them on the right, or under the
graph on a phone. **Expand** adds that node's own links. Each kind of link
shows its latest twelve at first; **Show more links** shows up to fifty, and
the list says how many more there are. **Open** goes to the node's page, and
the quote mark beside a link opens the message it rests on. **Remove** takes a
node off the picture.

The chips above narrow which chats the links come from (a period, an agent, a
project) and which kinds of node are drawn. Chapters are hidden until you add
them. The machine chosen in the rail applies too.

Topics, chapters and choice subjects exist only for chats Ragabond has annotated
([Insights](insights.md)); when some chats are not, a line above the graph says
how many are covered. Nothing here is written by the graph: every link is one
Ragabond already stores, and forgetting a chat removes its links.

## Keep your place

The dashboard follows accepted history changes announced by the Ragabond service.
Each event identifies affected machines and revisions. The dashboard rereads
through the ordinary authenticated history routes.

- **Lists of chats and memories** (the overview, the rail, recent chats, the
  session list beside a transcript, the agent, machine and project pages, and
  the memory pages) show what is new within a few seconds.
- **An open transcript** gains new messages at the end while you are at the
  bottom of the chat, and the view follows them. Anywhere else in the chat, an
  **N new messages** button appears instead; choose it to go to them. Text
  already shown never changes by itself: if Ragabond re-reads an earlier message,
  **Show updated messages** applies it.
- **A submitted search**, of chats or of memories, keeps its results and
  filters until you submit again, including when you open a result and return
  with your browser's Back button.
- **An open memory record** changes only when you choose **Check for
  updates**.

Chats and memories from other machines arrive as the service accepts changes.
With more than 16 dashboard tabs open at once, load updates yourself using
**Check for updates** at the foot of the rail. It reads again everything the
page shows, including an open transcript.

If the connection drops, in the browser or between the dashboard and the
service, it reconnects by itself and then catches up.

To show new conversations, [refresh your chat history](synchronization.md#refresh-now).
The dashboard follows the index as it updates.

If a request fails, an error panel names what could not load and offers
**Retry**. A connection error means the browser could not reach Ragabond, not that
chats or memories were deleted. Check the connection and that `mash dash` is
still running, then choose **Retry**.

## Ask Bondito

Bondito is the optional assistant in the dashboard. It can answer a question
about your chats and link to the messages behind its answer. It needs a model
service and API key you provide. [Set up and use Bondito](bondito.md)

## Save a transcript

Use the transcript's **Export** menu to download the whole chat as Markdown or
HTML, including tool output. **Export to PDF** opens a printable copy; choose
**Save as PDF** in your browser's print dialog.

For a stable copy, wait for indexing to finish first. Downloaded transcripts
may contain sensitive information.

Each chat has its own address, `http://127.0.0.1:8790/#/chat/<chat id>`.
With the [plugin](plugin.md), `/mash:export` finds the chat you mean and
opens it there.

## Export many chats at once

Open **chats**, then **export chats**. Narrow the list with the agent, machine,
project and time filters; every matching chat is exported, on every page,
unless you untick it. Choose **Markdown** to read or **JSON** for scripts, then
**Export**. Your browser saves one `.zip` file with a folder per project and a
file per chat.

![Export chats: filter the chats to include, then choose Markdown, JSON or a Ragabond archive](../assets/screenshots/export.webp)

Keep the page open until the download starts. If any chat cannot be read, the
export stops and saves nothing. Attachments are not included. The files hold
the chats in full, including anything sensitive said in them.

These exports and saved transcripts cannot be brought back into Ragabond. For a
copy Ragabond can restore, use
[a portable backup](backup.md#make-a-portable-backup). Chats from your other
machines appear through the [configured service](shared-index.md).

## Open it from your phone or another computer

Follow [Open the dashboard on another device](dashboard-access.md) to sign in
from a phone or another computer.

<span id="set-it-up-by-hand"></span>

For Windows or another HTTPS reverse proxy, [set up access by hand](dashboard-access.md#set-it-up-by-hand).

<span id="keep-access-private"></span>

[Keep access private](dashboard-access.md#keep-access-private) explains when the
dashboard requires sign-in.
