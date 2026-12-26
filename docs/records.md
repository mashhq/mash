# Use Ragabond memory

Ragabond can save a decision, a preference or a note with a quote from the chat
where it came up. Open the quote whenever you want to check the context.

## Inspect existing records

[Open a saved decision in the demo](https://ragabond.ai/demo/#/record/record-sign-in-tokens?node=laptop)
and select **open the message** below its quote. The demo jumps to the
message about keeping the refresh token in the device keychain.

![The memory page lists saved decisions and preferences with their project, machine and agent, with the selected decision and its evidence beside them](../assets/screenshots/memory.webp)

For your own history, run `mash dash`, open the address it prints, and choose
**memory**. Open a record to see its source, revisions, and related records.
[Find and filter memory in the dashboard](dashboard.md#inspect-conversation-records)

## Save a conclusion

With the [Ragabond plugin installed](plugin.md#start-with-the-plugin), ask an agent
in the conversation to save a decision for future sessions.

> Remember that this project keeps its refresh tokens in the device keychain.

In Claude Code, you can also use `/mash:save-memory`. In Codex or Copilot,
ask the agent to use the `save-memory` skill.

Use a note for anything worth keeping that isn't a choice, such as where a
service runs or when a job resets.

> Note that the staging database is reset every Monday.

The `save-memory` skill handles decisions, preferences and factual notes.
In Claude Code, use `/mash:save-memory` for any of these. Check the saved
statement in the agent's reply, then open **memory** to see the quote in context.

Before saving, the agent looks for memories that already say the same thing,
on all your machines. After saving, Ragabond tells it about current memories in
the same project that are about the same subject but may say something
different, such as "use tabs" against "use spaces", with when and on which
machine each was saved. The agent then asks you whether the new one replaces
the old one or both hold. Ragabond only suggests these; it never links them or
picks one.

The agent also picks a topic icon for what it saves, such as a rocket for a
deploy rule or a key for sign-in, from
[a fixed list](record-tools.md#save-a-conclusion). The dashboard draws it
beside the record so a long list is quicker to scan. A record saved without
one, including everything saved before icons, gets the nearest icon to its
statement when the dashboard shows it. That match uses the search model
already on your computer, so nothing is sent anywhere; without an installed
model the record shows its kind's icon instead.

## Recall records

In a later conversation about the same project, ask “What does Ragabond remember
about refresh tokens? Show me where we decided that.” In Claude Code, you
can also use `/mash:show-memory refresh tokens`.

`show-memory` retrieves saved records. Use the `history` skill to find the
original conversations, including decisions that were never saved as memory.
In the dashboard, a search lists matching memory above the chats it finds:
[Find and read a chat](dashboard.md#find-and-read-a-chat).

Memory is found by its words: in the statement, the reason and the messages it
quotes. A longer word also finds words that begin with it, so "deploy" finds
"deploys"; other word forms are not matched, so try the form you would have
written.

The plugin starts each session with an index of the project's memory, and
brings relevant memories in again when the agent reads a file. The index is
one short line for each established record that still holds, grouped by kind:

```text
Decisions:
- [4f2a9c01b7e3] "Use stock PostgreSQL for the history database"
Preferences:
- [91c05d2e88aa] "Prefers short answers" (saved on laptop)
+7 more: use recall_records
```

Each line gives the record's key, its statement (up to 80 characters) and the
machine that saved it when that is another one. The agent reads the whole
record, its reason, dates and sources with `get_record` and the key only when
it needs them. Candidates, records with a stale source and records in
conflict are never listed; the last line counts them and points to
`/mash:review-memory`.

To see which memories an agent had in one chat, open the chat in the
dashboard: **Recalled in this chat** tells the ones it was given at the start
from the ones it asked for
([Find and read a chat](dashboard.md#find-and-read-a-chat)). An agent can ask
the same with `list_records` and `recalled_in` naming the chat; with `reads`,
the counts are of that chat's reads.

When there are more records than fit, the index shows this project's before
your personal ones, and within each those agents asked for in the last 90
days (most asked first), then those you confirmed or reviewed in that time,
then the newest. Being shown at session start does not count as being asked
for. The index holds at most 50 lines and 4,096 bytes. Records beyond that
stay behind `recall_records`, counted on the last line. Run `mash status`
inside the project to see how much of the budget its memory uses:

```text
Memory for project (repository git@github.com:you/project.git): 48 in force · 2 to review · session index 4033 of 4096 bytes · 7 not listed: use recall_records
```

When records are left out, replace older ones that no longer hold (see
[Correct or replace](#correct-or-replace)) so the useful ones stay in view. The
index is shown once, when the session starts, never with each message. If
Ragabond cannot answer, the session says so in one line and suggests
`/mash:status` instead of staying silent. An agent can also search past chats
for decisions Ragabond hasn't saved as memory. [Use Ragabond from an agent](agents.md#try-it)

## How saving works

Ragabond checks the quote against the original chat. That gives you a source to
read yourself. Agents can still miss or misread what you meant.

![A saved decision with its reason, the quoted message it came from, and its revision history](../assets/screenshots/record.webp)

- The agent can establish decisions and preferences based on your own words.
  Other interpretations may appear as **candidates** that need review.
- A note is saved only when you ask for one, so it never waits for review.
- The agent can save its own choices as agent decisions. Your decisions take
  precedence over the agent's choices.
- If an indexed chat changes and the quote no longer matches, Ragabond marks
  the source as stale and leaves it out of ordinary recall.

Saving uses the agent already running. The plugin can notice conclusions
as you work and periodically remind the agent to save anything it missed.
In Codex, review changed plugin hooks in `/hooks` to enable them.
[See what the plugin does automatically](plugin.md#what-happens-without-asking)

Set `MASH_RECORD_CAPTURE=off` to stop automatic memory capture while keeping
recall. Set `MASH_RECORD_RECALL=off` to stop automatic memory recall while
keeping chat hints. [Plugin settings](plugin.md#what-happens-without-asking)

## Correct or replace

If a record is wrong or you changed your mind, ask the agent to update it
using the conversation where you made the correction. Use the `review-memory`
skill, or `/mash:review-memory` in Claude Code, for candidates, stale sources and
conflicting decisions. Looking at a record leaves its status untouched.

### What needs you

Some memories wait for a decision only you can make. The dashboard's Memory
page says how many in one line, **4 need you · Review**, and the **Needs you**
page lists them under the reason each one waits:

- **Conflict:** two current, established memories in one project were linked
  as saying different things. Choose the one that holds.
- **May conflict:** two current, established memories in one project, on the
  same or different machines, are about the same subject but say different
  things. Ragabond found them by their words; nobody linked them. Choose the one
  that holds, or say both hold.
- **Unconfirmed:** an agent read this from your words but was not sure. Keep
  it, fix it or withdraw it.
- **Source changed:** the message it quotes changed or is gone, so agents no
  longer see it. Cite it again or withdraw it.
- **Not asked for in 90 days:** an established memory that no agent has asked
  for in 90 days and you have not confirmed since. It still reaches agents;
  say whether it still holds. Ragabond gives this reason only when its usage log
  reaches back the 90 days: not while the log is off, newly started or
  cleared, or kept for less than 90 days. A memory an agent was only shown
  at the start of a session, or that you opened in the dashboard, was not
  asked for.

A memory appears once, under the first reason that applies. When nothing
waits, the Memory page says nothing and the queue is one line.

Your decision about a memory is a **review**. Make it with the buttons on
the [Needs you page](dashboard.md#memory-that-needs-you), or tell an agent,
which reads the same queue with `list_records` and `needs_review: true`. It
works from any of your machines, whichever one saved the memory:

- **Keep** an unconfirmed memory: it reads as established everywhere.
- **Withdraw** one that no longer holds: agents stop seeing it.
- **This one holds**, for a conflict or a possible one: the other memory is
  withdrawn, on whichever machine saved it.
- **Both hold**, for a conflict or a possible one: the two stop being
  reported as conflicting until one of them is corrected.
- **Still holds**, for one not asked for in 90 days: it is not raised again
  for another 90.

A review never rewrites the memory. It is kept beside it, with when it was
made and from where, and applies to the wording you saw: if the machine that
saved the memory later corrects it, the review no longer applies and the
memory may wait for you again. From the dashboard, **Keep** is offered for an
unconfirmed memory only when it quotes something you typed; an agent can keep
any, by quoting your answer.

Changing a memory's words or the messages it cites happens with an agent, on
the machine that saved it. **Review with my agent** copies a prompt such as
`/mash:review-memory rec_a3 rec_b7 (conflict: keep one)` for an agent with
the Ragabond plugin, and names that machine when it is another one. The agent
shows you each memory and changes one only on your answer.

You can also ask the agent to forget a record. That removes its revisions
and quotes. If you [forget a cited chat](privacy.md#remove-a-chat), Ragabond also
removes the dependent records.

## Backfill earlier memory

Backfill is an optional review of older chats that can suggest memories. It
uses your signed-in Codex or Claude Code and sends selected chat text to
that agent's service, using its token budget. Normal indexing and
`mash init --yes` leave backfill off.

You can choose it during interactive setup for chats active in the last
three days. Run this command to review already indexed chats later.

```sh
mash init --yes --no-index --no-agents --backfill-memory codex
```

Use `claude-code` in place of `codex` if you prefer. Review the suggested
memories before relying on them. Ragabond stops after 100 chats or an unfinished
review, with up to ten minutes per chat. Run the command again to continue.
Ragabond skips completed reviews unless the chat changed.

<span id="shared-records"></span>
### Records across machines

The configured service retains each machine's records. Recall reaches all of
them: a decision about a repository or a personal preference saved on your
laptop is recalled on your desktop too, marked with the machine that saved it,
such as "(saved on laptop)". This machine's records come first. When several
machines saved the same statement, it is recalled once. Records about a
project path or a single chat stay with the machine they name, because
another machine's paths and chats are not this one's.

Choose a machine in the dashboard to inspect its memory and supporting chats.
[Read a record's source](dashboard.md#inspect-conversation-records)

In the terminal, run `mash memory --all-machines` to include the service group.

### Projects: renamed repositories, worktrees and moved folders

Memory belongs to a project: a repository, known by its address in any
spelling (`https://github.com/you/atlas.git`, `git@github.com:you/atlas` and
`you/atlas` are one), or a folder on one machine when there is no
repository. Each record keeps the address or folder it was saved under, and
reads name its project beside it.

- **A renamed or transferred repository** keeps its memory. When chats in one
  folder on one machine move to a new address that kept the repository's name
  or its owner (`you/atlas` becoming `team/atlas`, or `you/atlas` becoming
  `you/globe`), Ragabond joins the old address to the new one by itself. The
  first session after the rename already recalls what was saved before it.
  `mash status` names the project and the earlier addresses its memory is
  also saved under.
- **A Git worktree** recalls its main checkout's memory: it has the same
  `origin`, and Ragabond takes its folder for the main checkout's.
- **Anything else is joined by hand**: a fork, a repository whose name and
  owner both changed, a folder without a repository, or a folder that moved.
  `mash doctor` names the cases it sees, with the step to take. Ask your
  agent, for example “Make kojah/atlas part of team/globe in Ragabond”; it uses
  the `projects` tool, and the link is one entry that changes nothing saved,
  so detaching it undoes it.
- **Records saved in the wrong place** move. Ask “Move the decisions saved
  under /home/you/scratch to the atlas project” or “Make this chat's notes
  part of the project”. The agent shows what would move, such as “7
  decisions, 2 preferences from /home/you/scratch to github.com/you/atlas”,
  and moves nothing until you agree. A moved record keeps its statement,
  sources and review, and its history shows where it came from, so moving it
  back undoes the move. Records any of your machines saved move to a
  repository or to your personal memory; a folder or a chat is one machine's,
  so only that machine's records move there.

Chats follow the same projects: a renamed repository's chats, a worktree's
and those of a folder joined to a project are listed together in the
dashboard's Projects list and found with `--project`
([Narrow the results](search.md#narrow-the-results)). The dashboard's pages
for describing and linking projects and moving records come in a later
release.

## Back up records

[Ragabond's portable backup](backup.md#make-a-portable-backup) includes your
memories, their revisions and the quoted chat text. Treat it as privately as
the original chats.

<span id="check-for-duplicates"></span>
<span id="relate-conclusions"></span>
<span id="review-an-older-chat"></span>

## Call the memory tools directly

For tool arguments and examples, see [MCP tools for saved memory](record-tools.md).
