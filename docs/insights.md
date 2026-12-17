# Explore your history with Mash Insights

Open **Insights** in the Mash dashboard and it starts on **Your month**: a
short reflection on a month of your agent chats, with what you worked on and
prioritized, where you work well, your habits in your largest projects, the
friction you kept running into with a fix for each, what you keep asking
agents for and could automate, and a few questions, each backed by quotes
from your messages. [Read your month](#your-month) It and the analysis
tabs need the Insights runtime: run `mash insights install` once.

The tabs after it go further: **Usage** charts activity across agents,
projects and machines. Use
**Explore** to ask a quantitative question with SQL, choose a chart and save
the query as a saved chart. **Themes** finds recurring subjects and groups related
chats. SQL executes in the Mash service against PostgreSQL logical views. A
Python runtime beside the service runs numerical analysis on bounded
selections returned by that service. Results are data with a chart hint; the
dashboard and your agent draw the charts.

## Make a report for your work

**Your month** is a preset report. Choose **Customize report** to keep its
sections in a report of your own, or open **Reports** and choose **New report**.
A report combines measured facts, written sections and charts.

Give it a title, then choose its scope:

- **Month** selects a calendar month. Leave it empty to use the last complete
  month whenever you open the report.
- **Dates** selects a fixed range, including the whole **Through** day.
- **Rolling** selects a number of calendar days ending today.
- **Time zone** determines where days and months start, including daylight
  saving changes.
- **Projects**, **Agent types**, **Custom agents / exporters** and **Machines**
  narrow the history. Categories combine: a chat must match every category
  you select. Choose an exporter to read only that custom agent's history.

Under **Contents**, include or exclude sections, move them up or down, and
choose normal or wide sections. Save a chart in Explore or Themes, then choose
it under **Saved chart to insert** and press **Insert chart**. The report keeps
that chart's definition: later edits to the original saved chart do not change
the report. Its query runs within the report's period and scope; chart filters
can narrow that selection further, but cannot expand it.

## Ask your own question

Under **Contents**, type a question under **Your own question** and press
**Add question**: "What tech stacks do I lean towards?", "Where did I get stuck
this month?", "What steps do I go through before a public release?" or "How
much agent time went to tests last week?". Each question starts with **Report
period**. Choose **All history** beside it for questions such as "Did I ever
consider MongoDB?"; the report's project, agent, machine and other filters
still apply. Changing that choice clears the question's saved method so it
can plan for the new range. The report's other sections keep their own period.

Press **Answer** to use [Mashy's](mashy.md)
model: its `model` plans and runs quick relevance checks, and its
`reflection_model`, when set, reads and writes.
Dates named in a question can narrow its range further. Reading limits and
spending budgets still apply to all-history questions.

Mash first says how it read the question ("Read as: ..."). When the
question has other readings, they appear as buttons that ask again that
way. When readings would differ in method or cost, Mash asks which you meant
before answering. When your history cannot answer it (work outside your
agents' chats, a profile of you, a comparison with other people), Mash says
so and offers nearer questions it can answer. Projects, agents, machines and
days the question names are matched against your history's own names; a
name that matches nothing is reported with the nearest ones instead of
guessed.

Mash then answers by the cheapest method that can, step by step:

1. memory you saved;
2. counts and lookups over your history, including the
   [notes](#annotate-chats) a model already wrote of your chats (goals,
   outcomes, where work got stuck, your design, technology and process
   choices, topics) and their chapters, and the topics and subjects grouped
   from them. Questions about your tendencies start by counting: how many
   chats chose each technology or hit each kind of snag, with the spellings
   of one technology ("pg", "Postgres") counted as one subject, and how many
   chats fall under each topic;
3. grouping similar notes and finding the steps that recur in order, with no
   model;
4. a model extracting cited claims from what those steps found, the largest
   groups first; the answer may only combine those claims;
5. a model reading chats themselves, after you approve a budget. Usually it
   reads every chapter of up to 12 chats: those an earlier step found, or
   else the ones search ranks first for your question. When the answer may
   lie further afield, the plan can instead search more widely: Mash picks
   candidate chapters by search, by your notes and by topic (moving on to
   the topics beside and above those when they hold nothing), has a quick
   check test them (over their notes, or your own lines where a chat has
   none) and reads the ones that pass. The budget shows how many chats or
   candidates, how many chapters it may read, and a likely and a largest
   cost; it never spends more. This reading step waits until you press
   **Approve and read**. The answer says what it read (and for a wider search, what it
   tested and why it stopped), and shows that something happened in at
   least so many chats, never how often. How-often
   questions are counted from notes instead, or tested on a random sample
   with a range. Beside a search, Mash offers to annotate those chats so the
   next such question counts from notes;
6. saying what your history does not record.

The model only writes a plan of these steps; Mash checks it against a fixed
set of lookups and limits, prices the model work before sending anything,
and runs every lookup itself. A piece no lookup can express is named under
**Not modelled**; a query a model writes is used only as a last resort and is
shown. Each part of the answer links to the messages it rests on, and its
numbers come only from Mash's counts. Above the answer, a line for each step
says how it was made (**Counted from history**, **From notes a model wrote
earlier of 41 chats**, **Clustered from 12 chats**, **A model's reading of 30
notes**, **Read raw chats: 18 of 230 chapters**), marks a count that stands
in for what you asked (time running test commands for time spent on tests) as
**a proxy**, says how many of the period's chats have notes and what the model
requests cost. **How this was answered** lists the steps.
If search fails while finding chats to read, the reading step shows the
failure and its reason. Resolve the search problem before asking again.

Before extracting more claims or asking to read chats, Mash may try writing
the answer from the evidence already collected. It keeps that answer only
when the model judges every planned need answered and the citations pass
the usual checks. Otherwise it discards the draft and continues the plan;
the attempt still counts toward the estimate and actual cost. This judgment
can be wrong, so follow the citations when the exact detail matters.

Every answer a model helps with also shows its estimate: once the steps that
need no model have run, Mash prices the rest from what they found (planning,
which is already spent, extracting claims, reading chats and writing the
answer), the way it estimates [annotation](#annotate-chats): four characters
to a token, and replies as long as such replies run, or as long as this
model's replies to annotation measured where that is more. The line says the
likely tokens and the most they could come to, in dollars where the model
service lists its prices, then what the work actually cost. Only reading
chats asks first; anything else runs on its estimate, and stops sending once
it would pass the likely estimate by the margin your annotation settings
allow (`estimate_margin_percent`, 20% unless set), keeping what it found and
saying it stopped.

While a question runs, its header shows which steps are running and which
have finished. Checked answer passages appear as they arrive; they can change
before the answer finishes. **Stop** cancels the request and clears those
unfinished passages. Asking again starts a new request.

Answers are never kept. The report keeps the plan the first time the
question is answered, so **Answer again** runs the same method over history
as it is then and says **Saved method (DATE), run now**. When you ask the same
kind of question again, an answer offers **Save this question**: Mash keeps
the method and your wording, never the answer, and a later question in the
same words, over any period or project, runs that method and shows the
saved wording it matched. A question that counts or groups differently is a
new question. Saved questions are listed in the report editor, where you can
add one to a report or remove it. **This answer is wrong** keeps the
question for testing how Mash answers and changes nothing else. Mash never
builds a standing profile of you, and never scores or compares people.

Each question is recorded in the [service's usage log](privacy.md#the-services-log-of-history-reads)
by the shape of its plan (its steps, without your words, dates or projects),
with how long it took and what the model cost, as `operation` `question`, so
the questions asked again and again at high cost can be turned into stored
counts.

Choose **Save and read** to open the report. Saving, changing its title, moving
sections and changing widths do not call a model. Measured sections and charts
load from the selected history. With [Mashy configured](mashy.md), you can ask
it to write individual sections. Each section keeps its own result and status;
if one fails, **Retry this section** leaves successful sections in place.
Opening a saved report does not automatically request missing prose.

Under each section a quiet line says how it was made: **Counted from** the
report's chats, **Clustered from** them (the chat map), or **A model's reading
of** the chats a written section cites. A chart that reads sessions, busy time,
programs, references or annotations adds **Covers 1,480 of 1,650 chats** when some chats
have not been derived or annotated yet, or were derived by an older rule;
open it to see what each field lacks. Mash derives sessions, busy time,
programs and references as each chat is written and brings older chats up to
date in the background after an upgrade, so for those the line goes away on
its own; annotations cover the chats you have annotated.

Changing the period or filters selects different evidence. Existing prose is
reused only for the same scope and period, and changes to its supporting history
mark it out of date. Refreshing evidence does not pay for a rewrite: choose the
section you want Mashy to write again. Forgetting supporting history removes
the affected saved results.

The public demo keeps report definitions only while the page is open. Scoped
counts come from its fictional chat excerpts; model generation requires your
own Mash installation.

## Your month

Choose a month in **Your month**; it opens on the last complete calendar month
in your home time zone, and the month in progress is offered as, for example,
“December 2026 so far”. The home zone is the machine running the dashboard's
zone unless you choose another under **Settings › Insights**, or with
`time_zone` in your configuration's `[analytics]` table:

```toml
[analytics]
time_zone = "Asia/Ho_Chi_Minh"
```

Every phone and computer that opens the dashboard shows the same months, days
and hours in that zone, whichever zone the device itself is in, so a month is
written once. `mash status` reports the zone in use as
`configuration.home_time_zone`.
Mash measures the facts itself: how many chats it read from which agents and
machines, your busiest weekday and hour, the repositories you worked in and
their shares, instructions you repeated and late sessions. These are counts of
recorded activity, not hours worked. Chats a script or another agent started
[headless](#tell-chats-you-opened-from-headless-runs) count and appear in
topics, but their prompts stay out of the repeated instructions, the friction
counts, the projects' habits and the sample Mashy reads.
Before the month is written, **What you worked on** lists its six largest
repositories and folds the rest into one **Other** row; the agents and
machines under it are cut the same way.
Two Insights charts sit in the sections they support, for the month and the
machines its reflection read: a weekday-by-hour heatmap of the prompts you
typed, in the home time zone, under **A pattern in your time**; and the
[map of related chats](themes.md), coloured by Mashy's topics once the month
is written, under **What you worked on**. They load after the text, as you
scroll to them, and the map takes as long as it does in the Themes tab.
Pointing at a heatmap cell names its day, hour and prompts; clicking or
tapping one lists the chats you prompted in that hour, and a topic's,
repository's or area's bar lists its month's chats the same way, each opening
its transcript. For
a month's phases of work, use the
[project timeline](themes.md#follow-a-projects-phases) tab.

Every item on the page leads with a topic icon on a small tile, from the
[same fixed list memory uses](record-tools.md#save-a-conclusion). Mashy picks
an icon for each topic, strength, habit, friction item and fix, repeat,
question and the time pattern when it writes the month, and Mash refuses a
name that is not in the list; each area keeps one icon of its own. A month
written before icons, and the records under **What you settled**, get the
nearest icon to their words from the search model on the computer running the
dashboard, or a plain one for the section when no model is installed. Such a
month is not written again just for its icons.

A tile's colour says what the item is, never how it is doing. Each topic and
each area has a colour of its own, which its share bar and, for a topic, its
chats on the map share. A habit, a strength and a repeat take their project's
colour, the same wherever that project appears on the page, and are neutral
when their messages span projects. Friction, questions and the time pattern
are neutral, and a fix takes the action colour.

[Mashy](mashy.md) writes the rest, with the model service the Mash service
is configured with (each request goes through the service, which keeps the
key and counts what it spends): when you open a month that has chats and nothing written, it starts
writing by itself. Each section appears as it finishes. It reads the month's facts,
its chat titles and first prompts and a bounded sample of its messages, may
look up up to ten more (reading a chat around a message, or searching the
month), and then writes. A different model can write months than answers
chat: set `reflection_model` beside `model` in `[assistant]`.
[Configuration](configuration.md)

Mashy names the topics and Mash counts each topic's share of the month's
chats. Mash checks the writeup before keeping it: every quote must be the
exact words of a message from that month, every topic must name the
month's own chats, and together the topics must hold all but a tenth of the
month's chats (Mashy places each chat in one or two topics by number, so none
is lost copying long lists), and Mashy's own prose calls you "the person"
(they, them), never he or she; quotes are your own words and are not
checked for it. A section that fails validation goes back to Mashy
once, with the failing fields named. If it fails again, that section is not
saved and the page says why. Successful sections stay. Use **Retry this section**
to ask again; opening or refreshing the report never retries a failed section.
Paid friction scores are reused when their input is unchanged. Without Mashy set up, the
page shows the facts and a link to set it up in Settings.

Agents read a month's facts with `analyze_history` (`action: "reflection"`),
naming the home time zone, but do not write reflections; Mash is the only
writer.

Mash keeps each written section for its selected period and scope. Rewriting
one replaces that section without replacing the others. A month is
known by its start, its end and the clock its time zone keeps through it, not
by the zone's name: a month written for `Asia/Ho_Chi_Minh` is found when the
home zone is named `Asia/Saigon`, and Berlin and Paris share their months. When the
month's history changes, for example a chat added later, or its memory
changes, for example a decision saved in it is revised or replaced, or you
keep or withdraw it in a review, it is shown marked as out of date, with
an option to rewrite each affected section; Mashy does not rewrite it by itself. Your month counts memory
as you reviewed it: a memory you withdrew in a review is withdrawn in the
month of the review, and one you kept is no longer unconfirmed. A memory saved in March marks only March.

The month's facts are kept beside its reflection with a fingerprint of the
month's history that the service computes in a fraction of a second, and are
served again while it is unchanged, so a month you open again appears at once
instead of being read whole. Any change to the month's messages, its chats'
titles, projects or starts, or the machines' coverage, forgetting a chat, and
any change to the memory saved, replaced or withdrawn in the month, a
review that keeps or withdraws one of them included,
changes the fingerprint and has the facts measured again; so does a new
version of the Insights runtime.

`mash forget` deletes at once every written reflection whose month held the
forgotten chat and every month's kept facts, so nothing from forgotten history
stays. Forgetting a memory does the same for every month written with it: the
months it was saved, replaced or withdrawn in. If the Insights runtime cannot
be reached then, or a month being read or written at that moment still holds
the chat or the memory, its copy is deleted or measured again when the month
is next opened.

### What you settled

**What you settled** shows the [memory](records.md) the month saved: how many
decisions, preferences and notes were first saved in it, by project, and how
many of them still stand. Choose a project to see one of its records with the
words it quotes, a link to that message in its chat and a link to the record.
**Changed your mind** lists the records the month replaced, as what it was and
what it is now, with both quotes; **Withdrawn** lists the ones ended with
nothing in their place. Mash counts all of it from the saved records each time
the page is shown, on the machines the month read, and lists at most eight
projects and five changes of each kind. A month that saved, replaced and
withdrew nothing has no such section, and a service from before memory could
be counted leaves it out. A record whose quoted message has since changed or
been forgotten is shown without its quote.

Mashy is told what the month settled so that it does not suggest saving what
is already saved, but writes nothing in this section.

**What agents leaned on** lists up to three records your agents asked Mash for
most in the month, whenever they were saved: how often each was asked for, by
which agents, with a link to the record and to the message it rests on. Mash
counts this from the service's [usage log](privacy.md): an agent recalling,
listing or looking up a record counts, and Mash's plugin showing one unasked
does not. The section is absent for a month the log holds no asked read of,
which is every month before the log began and any month on a server that keeps
none. It is a reading of the log when the month's facts were measured, so it
does not mark a written month out of date, and Mashy is never shown it.

### Priorities, habits, friction and repeats

**What you prioritize** shows what the month's chats attended to beyond their
subject. Mashy tags each chat with one or two areas from a fixed list, and Mash
counts each area's share of the month's chats; a chat in two areas counts
toward both, so the shares can add up to more than 100%. Like topics, the
areas must cover all but a fifth of the month's chats, which leaves room for a
chat that attended to none of them, so a share is of the whole month. Choose one of
your largest projects to see its own chats' shares.

| Area | Covers |
| --- | --- |
| UI and UX | Interfaces, layout and interaction |
| Performance | Speed, memory and cost |
| Reliability | Bugs, failures and recovery |
| Code quality | Structure, refactoring and naming |
| Testing | Tests and checks |
| Docs | Documentation and guides |
| Tooling and deploys | Build, CI, deployment, infrastructure and agent setup |
| Security and privacy | Secrets, access and masking |
| Product | Scope, features and positioning |
| Data and research | Data, analytics, benchmarks and experiments |
| Communication | Talks, posts, launch material and other writing for people |

**Your habits by project** covers the month's three largest repositories by
the prompts you typed, among those with at least eight chats you began
yourself (not started headless): fewer than that is too little to call a
habit. Mash counts each one's chats, prompts and interruptions; Mashy writes
one or two tendencies for each, quoting only that repository's chats.

**Friction and fixes** names one to three things that kept slowing the work,
each with a fix and, where useful, actions you choose to take: save a memory,
draft a skill, or an `AGENTS.md` change for your agent to apply. Mash applies
none of them itself.

Friction is counted only with a decision service
([`[decisions]`](configuration.md#friction-decisions), off unless you set it
up). When Mashy writes the month, Mash sends each prompt you typed in a chat
you began, except a chat's first prompt, with the end of the agent's message
before it, and the service judges whether you pushed back on or corrected the
agent. The section then says how many prompts and chats that was, and Mashy
reads the highest-scored ones and the chats around them before it names any
friction: a score is not proof. Each prompt is judged once: the scores are
kept with the month, as message references and numbers without text, and
every later read counts from them. Writing the month again sends only the
prompts added or changed since, and counts friction from the kept scores and
the new ones together; until then a new prompt is left uncounted. Forgetting
a chat removes its scores. If the service refuses part-way or the scores do
not come back with the month's facts, Mashy does not write the month and the
page says why, with Try again, which sends only what is still unscored.

Without a decision service nothing is counted: Mashy finds friction only in
the messages it reads and names no counts, and the section says so.

**You keep asking for this** lists up to four things you asked agents for
again and again, with how many times and in how many separate lines of work
(a fork or resume of a chat counts once), and a draft that could ask for you:
an `AGENTS.md` rule, a skill, a hook, a script or a memory, to copy and adapt.
Drafts use syntax highlighting when their format is known, including scripts
that declare their interpreter on the first line. Copy draft keeps the exact
original text. SQL, query parameters and Python examples are highlighted too.
Mash finds the repeats: the same line typed in at least three independent
chats, or lines that say nearly the same thing in different words, grouped by
the words they share once links, paths, numbers and common words are set
aside. Mashy is shown the Mash skills you already have, so it does not propose
one of those again. Commands you ask agents to run are not counted, because
recorded tool calls keep a tool's name, not its command.

A month written before these sections existed is written again by Mashy when
you open it, in the current form, and replaces the old one. Your month needs the Insights runtime: run `mash insights install`
on the computer that runs the Mash service. [Where Insights runs](#where-insights-runs)

## See what memory holds and whether agents use it

**Insights → Memory** answers two questions about [saved memory](records.md):
what it holds, and whether your agents use it. It counts records and reads,
and never scores or ranks you or an agent. Weeks and dates are in
[Insights' home time zone](configuration.md#insights-home-time-zone).

| Section | Shows | Choosing a mark |
| --- | --- | --- |
| **Saved each week** | Every record by the week it was first saved, coloured by project or by kind, including ones replaced or withdrawn since | Lists that week's records |
| **What agents asked for** | The eight records agents asked for most, each bar split by the agent that asked, and one row for records in use that were never asked for | Opens the record with its counts, or lists the ones never asked for |
| **Since an agent last asked** | Records in use, grouped by how long since an agent asked for each or you saved, changed or confirmed it | Lists the group; **Quiet for over 90 days** links to [Needs you](dashboard.md#memory-that-needs-you) |
| **Recalls that came back empty** | The times an agent, or Mash's plugin for it, looked for memory and nothing applied, by the project it looked in | Lists those recalls with the chat each came from |

Every listed record opens its own page.

The last three sections are counted from the service's
[usage log](privacy.md), so they reach back only as far as it does: 90 days
by default, and no further than the day the server began keeping it. The page
says the date its counts start from. Until the log covers 90 days, an old
record nobody asked for is grouped as **Older than the usage log, not asked for
since**, not as quiet. An asked read is an agent or a command recalling,
listing or looking up a record; Mash's plugin showing a record at the start of
a session or beside a file is counted apart, and the dashboard's own pages are
not counted. On a server with `[usage] record = false` the page shows **Saved
each week** and one line saying that Mash keeps no usage log. A section with
nothing to show is one line. The log holds no search words, so an empty recall
shows where and when it happened, never what was looked for.

The page reads four SQL queries over `memory_records`, `memory_events`,
`memory_reads` and `memory_misses`, described under
[Use Python](#use-python); an agent can ask the same with `/mash:analyze`.

## Annotate chats

Some questions need a judgment about each chat, not a count: what you set
out to do, how it ended, where it got stuck, and the design, technology and
process choices you made ("what stacks do I lean toward", "what do I do
before a release"). **Annotate** has a model note four things about each
chat, each citing the message it rests on:

| Note | What it says |
| --- | --- |
| Goal | One of build a feature, fix a bug, refactor, investigate, review, test, document, deploy or release, set up tooling, research, plan or design, analyse data, other, for the chat's main thread (a chat a program ran, such as a scheduled digest or an automated worker, is other; a release checklist or shared slides are documents, not a release); and one sentence |
| Outcome | Done, partly done, abandoned, blocked or unclear, judged from the chat's last messages against what you asked for last and citing the message that shows the result: work only announced is not done, a request you dropped for a new one is judged by the new one, and a chat that stops mid-task is unclear; and one sentence |
| Snags | Up to three moments the work got stuck or went wrong for you: a request you had to repeat, a correction or pushback, a report left unanswered, an error the agent could not fix; not a slip the agent fixed at once |
| Choices | Up to six design, technology or process choices you made or confirmed in your own message, each naming its subject |

Annotation reads each chat in two passes. First each chapter gets a note:
a few sentences on what was asked, what happened and how the chapter ended,
its snags and your choices, each citing a message of that chapter, read
within the chapter's own budget with your lines first, so a long chat is
covered whole. A chapter's note is kept: when a chat grows, only its last
chapter is noted again. Then the chat's goal, outcome, two to five short
topic phrases (such as "delta ingestion protocol"), its summary and chapter
titles are written from those notes and the chat's last ten messages (its
ending, with your last requests, each long message cut to its start and
end); each claim cites the note items it rests on, the outcome the ending's
message that shows it beside the items that show where the work stood, a
topic phrase the item whose words show it, and each sentence of the summary
the note items that show what it says (a snag or choice it mentions among
them), and through them the messages. The chat's snags and choices are its
chapters' own, with repeats left out; a choice is one you made in your own
message, never an agent's proposal you only approved as a whole, and a plain
question you asked ("should we…?") is neither a snag nor a choice. Every
statement is a whole sentence in English that calls you "the person" (they,
them), never he or she: a translation a model appends is cut off, and a
statement in another language or naming anyone's gender is sent back for
correction.

Press **Annotate** in a report, for the chats in its period and scope, or
beside one chat. Mash first shows what it would send: how many chats and
how many chapters to note (with those already noted), to which model service,
about how many tokens and, when the service lists its prices, about what it
costs, with the chats already annotated or left out.
Nothing is sent until you press **Annotate N chats**. The run then reads each
chat's dialogue (never tool calls or their output) by chapter, credentials
masked, sends each request once, and checks every note and that each quote
is in the message it cites, allowing one correction. A few chats are sent at
once (`concurrency`, 4 unless the service's configuration says otherwise). A
chat whose notes still fail is marked failed with the reason and the run goes
on; it stops when the model service refuses the key, needs credit, refuses
the request, limits requests, or five chats in a row fail, and before the
month's token limit would be passed. Nothing is retried by itself: a failed
chat shows as failed before in the next estimate. Nothing runs in the
background unless you [opt in](#background-annotation). A run never spends
more than you agreed to: before each request (a chapter's note, a chat's
pass, a topic's) it holds that request's most, its input and its whole
reply allowance, at the listed prices where the service lists them. When
what the run spent (what the service charged, else listed prices), what
requests in flight hold and that most would pass the estimate plus a margin
(20%, or the service's `estimate_margin_percent` for the group), in dollars
where the estimate had a price and in tokens, the request is not sent: the
run stops, says which limit and its numbers, and keeps what it wrote;
**Estimate the rest** beside it shows a new estimate for the chats it did
not reach. The month's token limit, and background annotation's daily and
monthly limits, hold the same way. A chapter noted before a run stopped is kept
for the next. You can
cancel a run; chats being sent finish their current request, and its
progress shows beside the button.

An agent can do the same through Mash's `annotate` tool, at your request: it
shows you the estimate first and starts a run only with that estimate's token
after you agree; the run records that your agent asked. `/mash:analyze` reads
existing notes with SQL before suggesting a run.

Notes written by the earlier one-pass annotator stay readable, marked as
such; annotating the chat again writes them by chapter.

Notes appear beside the chat under **Notes on this chat**, each opening the
message it cites. When the chat changes later its notes read as written
before; annotating it again replaces them. Subagent chats and chats with no
message from you are left out. Forgetting a chat deletes its notes, and
[exports](backup.md) never include them.

Correct a note from its **⋯** menu under **Notes on this chat**: choose
another goal or outcome, or say a snag or choice does not hold; **These notes
are wrong** marks all of them wrong. A correction is yours: it is kept with
the chat's notes and shown as **Corrected by you**, annotating the same chat
again (with a newer model or prompt too) does not replace it, and it counts
in the measures and in coverage like any note, with `source` = `person`. Once
the chat changes, the correction reads as written before, like the model's
notes, and annotating it again writes new ones. No model is called for a
correction. It is taken where settings changes are: on the computer itself,
or from a dashboard started with a services configuration. If the notes
changed since the page read them, nothing is changed and the page reads them
again.

Annotation runs in the Mash service, which needs a model service for it:

- **On your computer:** turn on **Annotate chats** in the dashboard's
  **Settings**, under Mashy, or add `annotate = true` to the
  [assistant's settings](configuration.md#the-dashboard-assistant), then run
  `mash services start`. The service then annotates with the same model
  service, model and key as Mashy, with or without containers, but without
  reasoning unless `annotation_reasoning_effort` asks for it: Mashy's
  `reasoning_effort` does not apply.
- **On a shared server:** add an `[annotation]` table to the server's
  configuration, naming each group that may annotate:

  ```toml
  [annotation]
  base_url = "https://openrouter.ai/api/v1"
  token_env = "MASH_ANNOTATION_KEY"
  model = "openai/gpt-5-mini"
  max_reply_tokens = 16000       # the most any request's reply may take, reasoning included, the default
  reasoning_effort = "none"      # reasoning off, the default; or "low", "medium", "high",
                                 # or max_reasoning_tokens = 2000 instead
  # reasoning_headroom_tokens = 8000  # room for reasoning beside each reply; 8000 when reasoning, else 0

  [annotation.groups.personal]
  max_chats_per_run = 200        # the default
  concurrency = 4                # chats sent at once, the default (1 to 16)
  monthly_token_limit = 5000000  # optional
  ```

  Set the key in the server's environment under the name `token_env` gives;
  for the Compose stack, `MASH_ANNOTATION_KEY` in its `.env`
  ([details](../deployment/compose/README.md#annotation)).

### What annotation costs

Where the model service reports what it charged for each request, as
OpenRouter does, Mash keeps that amount and shows it as **charged**. For a
service that does not, the cost is its tokens at the service's listed
prices and reads **about**, as an estimate: it leaves out cached-prompt
discounts and the price differences of the provider a gateway routed to. A
run, a month or a day that mixes both reads as an estimate.

A reasoning model bills its reasoning as output, often most of it, so
annotation asks for none unless the `[annotation]` table says otherwise:
OpenRouter is sent `reasoning: {"effort": "none"}`. On the planted check
(40 invented chats with known answers), reasoning off annotated 36 of 40
for $0.066 and recovered each chat's outcome, friction and topic as well as
effort `low`, which reasoned 82% of its output and spent about five times as
much a chat. Asking effort `low` of the chat pass alone (goal, outcome,
topics and summary) did no better on the same chats, for about four times
the cost a chat. `reasoning_effort` (`"low"`, `"medium"` or `"high"`) or a budget
in `max_reasoning_tokens` turns it on; OpenRouter is sent it as `reasoning:
{"effort": ...}` or `reasoning: {"max_tokens": N}` (set one, not both), other
OpenAI-compatible services take only `reasoning_effort`, and a model its
listing names without the `reasoning` parameter is sent neither.

Providers do not hold a model to a reasoning budget: a run asking for 2,000
reasoning tokens saw requests reason through 3,500 and lose their reply.
So while the model reasons, each request's reply allowance is its reply's
own room plus `reasoning_headroom_tokens` (8,000 unless set, 1,024 to
32,000, under `max_reply_tokens`), and that is what a run holds for the
request before it sends it: the run's dollar and token limits, not the
budget, bound what it spends. A reply cut off before it wrote anything
fails its chat with "The model spent its whole reply allowance reasoning";
one cut off later, with "ran out of room". Either way its charge is counted.

Estimates count each request at its reply's usual length plus the
reasoning it usually takes (none with reasoning off, the budget, or about
2,000 tokens at effort `low`), or at what the model's ten most recent runs measured per
request, reasoning included, where that is more (the status names it as
the calibration); each run records its requests and the reasoning tokens
the service reported.

### Background annotation

Background annotation keeps notes current without a run each time: once a
chat has been quiet for a while, the Mash service notes it by itself, within
daily and monthly token limits you set. It is off until you switch it on,
and it never runs in the dashboard, so it goes on while the dashboard is
closed.

- **On your computer:** with **Annotate chats** on, turn on **Background
  annotation** under it in **Settings**, choose the daily and monthly token
  limits and how long a chat must be quiet (an hour unless you change it),
  save and run `mash services start`. In the configuration file it is the
  `[assistant.background]` table
  ([details](configuration.md#the-dashboard-assistant)).
- **On a shared server:** add a `background` table to the group in the
  server's `[annotation]` configuration:

  ```toml
  [annotation.groups.personal.background]
  daily_token_limit = 200000     # tokens a day (UTC), input and output together
  monthly_token_limit = 2000000  # tokens a calendar month (UTC)
  idle_minutes = 60              # quiet time before a chat is noted, the default
  daily_cost_limit_usd = 0.50    # optional dollar limits, a UTC day and month
  monthly_cost_limit_usd = 5.00
  ```

Nothing is sent until you approve it. **Review the estimate** under the
switch shows how many chats it would note now and as they go quiet, about
how many tokens and dollars that comes to, and how many days of the daily
limit it takes; **Approve** starts it. A newer annotator, model or prompt, or
changed limits, wait for a new approval: Mash never spends again on a change
by itself.

Then, every minute or so, the service takes the quiet chats without notes
for their current content, a few at a time, newest first, and notes them as
a run does: by chapter, masked, each request sent once. A chat is noted at
most once in each quiet period, and a chat that failed stays failed until you
annotate it yourself. Your own runs go first.

The line under the switch says where it stands: working, up to date, waiting
for your approval, at its limit until the day or month turns, or paused.
**Details** lists the chats it is sending, how many quiet chats are left and
how many wait to go quiet, and the tokens and dollars spent today
and this month against the limits. **Pause** stops it after the chats it is
sending; **Resume** goes on. When the model service refuses its key, runs out
of credit, limits requests or five chats in a row fail, the service pauses it
by itself and the line says why; fix the cause, then resume. A chat it was
sending when the service stopped is marked failed rather than sent again, as
that request may have been charged.

Leave projects, agents or single chats out under **Details**, or from a
chat's **⋯** menu under **Notes on this chat**. Nothing they hold is sent,
by background annotation or by a run, and coverage counts them as
`excluded`. Forgetting a chat removes its exclusion with it. `mash status`
and `mash doctor` show the same line, and an agent reads it with the
`annotate` tool's `background` action; only you approve, pause and resume.

Notes are data for SQL and charts like the rest of your history: the
`annotations` view has each chat's goal and outcome with a `state` of
current, stale, failed or excluded, `latest` for the one that counts (your
correction of the chat as it is, else the newest) and `source` (`model` or
`person`); the `annotation_facts` view has one row per note with its cited
`message_id`;
`annotation_runs` has each run's chats and tokens. In **Explore**, the
`annotated_chats`, `friction_moments` and `choices_made` measures count the
current notes, for example outcomes by month or snags by project. Report how
many chats were annotated beside any count, since chats you have not
annotated have no notes.

### Topics

The topic phrases of your annotated chats are grouped into **topics**, so
"what did I work on" has a stable, countable answer: a few broad topics,
such as "Search and indexing", each holding narrower ones, such as "Qdrant
collection migrations", each holding the phrases of the chats about it.
Mash builds them in the manner of Anthropic's Clio: it embeds each phrase
with its search model, groups similar phrases into base topics, has the
annotation service name each one from its most typical phrases (and phrases
of the topics nearest it, so names tell neighbours apart), then groups the
names into one or two broader levels, each also named. A history with a
handful of topics has one level; a few dozen, two; more, three.

Base topics start as small groups of similar phrases; groups whose centres
are alike join, so one subject is one topic, a group whose two halves are
unlike splits in two, and a phrase unlike the rest of its group, or a group
only one chat names, is left in no topic rather than given a topic made up
around it ("X and Y" joining two subjects its phrases do not share is sent
back for correction). Base topics named alike join too, and so do siblings
the grouping names as one subject in other words. A broader topic of a
single member is not kept: that member stands at the level above in its own
name, so no name appears twice on one path; one that reaches the top beside
broader topics joins the broadest topic it is alike to, and otherwise stays
a topic of its own there (`top` in SQL says which topics are broadest).
Names and descriptions are in English, each description one whole sentence.

Topics are built at the end of an annotation run, with the same model
service, and the run's estimate says what that adds: **Then groups your
chats' topic phrases into named topics** with the most it would cost, or
**New topic phrases join the topics there are, without a request**. A new
phrase close to an existing base topic joins it without a request. The
topics are grouped again, with requests, only when enough new phrases wait to
be placed (a tenth of those grouped; phrases the last grouping left in no
topic do not count), when a topic lost its name, or when the
search model, the annotation model or Mash's way of grouping changed; when
nothing else is left to annotate, the button reads **Group topics**. A
regrouped topic keeps its identity, and a base topic its name, while it keeps
most of its phrases, so reports and filters that name a topic keep working.
Summarize and background annotation place a chat's phrases but never
regroup: that spend is yours to approve in an estimate of its own.

Under **Notes on this chat**, each topic phrase shows the topics it falls
under, broadest first. A report's **Scope** can be limited to **Topics**:
a chat counts when it falls under any of them, at any level.
Forgetting a chat deletes its phrases and clears the name of every topic
whose naming was shown them; the next run names those topics again.

Grouping needs the search model on the Mash service. `mash models install`
installs it; a service on your computer without containers reads Mash's models
directory, and in containers `mash services start` mounts it (on a shared
server, set `MASH_MODELS_DIR`, see the
[Compose guide](../deployment/compose/README.md#semantic-search)). Without it
the estimate says so and phrases wait.

In SQL, `topics` has one row per topic with `level` (0 for base topics),
`parent_id`, `title`, `description`, `top` for the broadest, and the
selected `chats` and `phrases` under it; `chat_topics` has each chat's topics
at every level (a topic carried up has no row at the level it skipped, so
count broad topics with `top`, not a `level`); `topic_phrases` has each
phrase with its base topic, or none. For chats by broad topic:

```sql
SELECT title, count(*) AS chats
FROM chat_topics WHERE top
GROUP BY topic_id, title ORDER BY chats DESC
```

In **Explore**, the `topic_chats` measure counts chats by `topic`, filtered
to one `topic_level` or to `topic_top`. Any query's selection takes `topics`,
topic IDs at any level. The `coverage` field `topic_hierarchy` says how many
chats' phrases are placed.

### Subjects

Choices name their subject as the chat put it: "pg" in one chat, "Postgres"
in another, "PostgreSQL 19" in a third. The same run merges these spellings
into **subjects**, one per thing, with a canonical name: Mash embeds each
spelling, splits them into neighbourhoods of similar ones, and the annotation
service puts together those in a neighbourhood that name the same thing,
never things that are only related (PostgreSQL and MySQL, Svelte and
SvelteKit). A new spelling joins the subject of the same spelling, or of a
nearly identical one, without a request; subjects are merged again when
topics would be regrouped, and keep their identity and name while they keep
most of their mentions. The estimate says what merging adds, and **Notes on
this chat** shows a choice's subject by its canonical name with the chat's
own spelling beside it. Forgetting a chat clears the name of every subject
whose merging was shown its spellings.

In SQL, `subjects` has one row per subject with its canonical name in
`subject`, the selected `chats` and `mentions`, and its spellings in
`variants`; `chat_subjects` has each chat's subjects; `subject_mentions` has
each mention as spelled. For the technologies you lean on:

```sql
SELECT subject, count(*) AS chats
FROM chat_subjects GROUP BY subject_id, subject ORDER BY chats DESC
```

In **Explore**, the `subject_chats` measure counts chats by `subject`. A
report's **Scope** can be limited to **Subjects of choices**, and any query's
selection takes `subjects`, subject IDs: a chat counts when its choices name
any of them, however spelled. The `coverage` field `subjects` says how many
chats' choice subjects are merged.

### Links between things

`graph_edges` reads, from the views above, the links the dashboard's
[graph](dashboard.md#explore-links) draws: chats in projects, chapters of
chats, choices to their subjects, references to pull requests, issues,
commits and files, chats in topics, topics in broader topics, memories citing
chats, and memories superseding, supporting or contradicting one another.
Each node is a `kind`, a `scope` (the machine for chats, chapters and
memories, the repository for commits and files) and a `key`; each link
carries the chat and message it rests on. `graph_nodes` names each node. The
files most chats in one project touched:

```sql
SELECT n.label, count(DISTINCT e.chat_id) AS chats
FROM graph_edges e
JOIN graph_edges p ON p.relation = 'in_project' AND (p.from_scope, p.from_key) = (e.from_scope, e.from_key)
JOIN graph_nodes n ON (n.kind, n.scope, n.key) = (e.to_kind, e.to_scope, e.to_key)
WHERE e.relation = 'references' AND e.to_kind = 'file' AND p.to_key = $project
GROUP BY n.label ORDER BY chats DESC LIMIT 20
```

Agents read one thing's links with the `explore_links` tool.

## Where Insights runs

SQL runs in the Mash server, so most of Insights works as soon as the service
runs. Themes, clusters, the project timeline and saved charts also need the
Insights runtime: a Python program beside the server that runs the numerical
analysis and checks chart hints against their rows. The runtime is off until you install it, on every
kind of service. [What the runtime can read](privacy.md#the-insights-runtime)

| Feature | Without the runtime | With the runtime |
| --- | --- | --- |
| SQL in **Explore** and `mash query` | Works | Works |
| Measures and the query builder | Works | Works |
| Usage charts in the dashboard and the trace view | Works | Works |
| Agent query tools (`describe_analytics`, `query_analytics`, the builder tools, `query_history`) | Rows work; a requested chart says the server has no runtime | Works |
| **Your month** and `analyze_history` reflections | Says to install the runtime | Works |
| Themes, clusters and related chats (`analyze_history`) | Says the server has no runtime | Works |
| The [project timeline](themes.md#follow-a-projects-phases) (experimental) | Says the server has no runtime | Works |
| Saved charts | Says the server has no runtime | Works |
| Python analyses with `from mash import insights` | Run in a [local runtime](#use-a-local-runtime-instead) | Run in a local runtime |

`mash insights install` turns the runtime on for the service on this
computer:

- **Without containers** (a new service on Linux or Apple-silicon macOS), it
  installs the runtime beside the service's other programs.
  [Install the runtime](#install-the-runtime)
- **In containers** (Windows, a service set up by Mash 0.4, or
  `--runtime docker`), it turns on the runtime's container, which Docker or
  Podman downloads. [In containers](#in-containers)
- **From the release bundle** on a server, set `MASH_INSIGHTS=on` in the
  bundle's `.env` and run `./install.sh` again.
  [The Insights runtime](../deployment/compose/README.md#the-insights-runtime)

Each computer keeps computing embeddings with its own installed model and
sends its requests through the Mash server, which signs the machine in and
passes them to the runtime.

Saved charts are kept on the service, one set for each group, so every
computer in the group sees the same charts.

If the dashboard or a command says the server has no Mash Insights runtime
running, run `mash insights install` on the computer that runs the service.
A Mash server you run yourself outside both needs the runtime's address in
its configuration.
[Run the Insights runtime](../deployment/compose/README.md#the-insights-runtime)

### Install the runtime

On a service that runs [without containers](local-search.md#without-containers):

```sh
mash insights install
```

```text
Installing the Mash Insights runtime 0.5.0 for the Mash service on this computer. A first install downloads Python and the analysis libraries, about 230 MB on Linux and 170 MB on macOS; they take about 0.7 GB on Linux and 0.5 GB on macOS on disk.
[1/5] The service here runs without containers (0:00)
[2/5] Downloaded uv 0.13.13, 20 MB (0:01)
[3/5] Installed Python 3.12 and the analysis libraries, 653 MB (0:05)
[4/5] The runtime runs (0:06)
[5/5] Restarted the service; it now runs the runtime (0:07)
The Mash Insights runtime 0.5.0 is installed.
```

The install:

1. Downloads Mash's own copy of [uv](https://docs.astral.sh/uv/), pinned in
   your `mash` and checked against a SHA-256 built into it.
2. Has that `uv` install a Python 3.12 of its own and the analysis libraries
   at the exact versions locked for your Mash release, from pypi.org and
   GitHub. The Insights package itself is built into `mash` and is not
   downloaded. Everything goes under `~/.mash/service/native`.
3. Checks that the runtime starts, then restarts the service so it runs the
   runtime as a fourth program beside PostgreSQL, Qdrant and the server.

It downloads about 230 MB on Linux and 170 MB on macOS and takes about 0.7 GB
on disk on Linux and 0.5 GB on macOS. The disk figures were measured on Linux
x86-64 and an Apple-silicon Mac; the download figures were measured on Linux
x86-64 and computed from the published packages for the others. The install
took 8 seconds on that Linux machine and 13 on the Mac with a fast connection;
allow a few minutes on a slower one. It has not yet been run on Linux arm64.

The install never uses or changes a Python or `uv` that you have: it reads no
`uv` configuration of yours, keeps no download cache and puts nothing on
your `PATH`. The runtime listens on 127.0.0.1 only and answers only requests
that carry a token generated for this service, which the Mash server holds,
so other programs on the computer cannot use it.

Only this command installs the runtime. The terminal wizard of `mash init`
asks once whether to run it; `mash init --yes` and the dashboard never do.

| Situation | What happens |
| --- | --- |
| Run again | Repairs a runtime that no longer starts; otherwise changes nothing. |
| After upgrading Mash | `mash services start` rebuilds the runtime for the new release as one of its steps. If that fails, the service starts without the runtime and says why; run `mash insights install` again. |
| The service is stopped | The runtime is installed, and the next `mash services start` runs it. |
| The service was last started by another Mash release | Refused: run `mash services start` first. |
| The service runs in containers | Turns on the runtime's container. [In containers](#in-containers) |
| No service on this computer | Refused: run `mash services start` or `mash init` first. |
| Intel macOS | Refused: Mash supports macOS on Apple silicon only. |

`mash doctor` notes a service without containers that has no runtime, with
this command as the repair.

To remove the runtime and keep using the service without it:

```sh
mash insights uninstall
```

It removes the environment, its Python and `uv`, restarts the service
without the runtime and says how much space it freed. Saved charts stay in
`~/.mash/service/native/data/insights` and are there again after a later
install.

### In containers

On a service in containers, `mash insights install` records `MASH_INSIGHTS=on`
in `~/.mash/service/.env` and, if the service is running, starts the
runtime's container and restarts the server so it uses it. Docker or Podman
downloads the runtime's image on that first start. A stopped service starts
with the runtime at the next `mash services start`, and every later start
keeps it. Run the command again to start a runtime container that stopped.

`mash insights uninstall` records `MASH_INSIGHTS=off`, removes the runtime's
container and image and restarts the server without it. Saved charts stay in
the service's `insights` volume and are there again after a later install.

A container service that an earlier Mash release set up ran the runtime
always. Its settings record no choice, so it keeps the runtime on until you
run `mash insights uninstall`.

### Use a local runtime instead

To work on Insights itself, or to use BERTopic theme discovery, install the
runtime on your computer from a source checkout of Mash. It requires Python
3.12 or later and [uv](https://docs.astral.sh/uv/getting-started/installation/).

```sh
just analytics-install
```

Then name the executable in your node's TOML configuration and restart the
dashboard. Use the path shown by `uv tool dir --bin`, or the bare name when it
is on your `PATH`.

```toml
[analytics]
executable = "/home/you/.local/bin/mash-insights"
```

With this setting Mash runs that program for charts and analysis and leaves
the service's runtime alone. Its saved charts are files beside your
configuration, separate from the service's. Remove the setting to go back.

For BERTopic, install its extra from the same checkout root.

```sh
uv tool install --force './insights[bertopic]'
```

BERTopic uses Mash's installed local embedding model. Install missing model
assets with `mash models install`. The [Themes guide](themes.md#use-bertopic-from-python)
shows how to run it from Python.

Ordinary activity charts and SQL need no model service or API key. Optional
model-assisted interpretation uses the service configured for [Mashy](mashy.md)
and asks for permission before sending selected excerpts.

## Start with a useful question

- **Usage** links daily prompting, agent comparisons, machine usage and session
  durations. Its question selector also shows model usage, response length,
  recorded turn spans and measured tool durations.
- **Activity** charts conversations and messages by week, agent, project or
  machine.
- **Themes** shows recurring subjects over time and groups related chats or
  turns. Choose all chats, selected chats or one conversation. Read the
  [Themes guide](themes.md) for dashboard and Python examples.
- **Project timeline** shows overlapping phases of work with dated activity
  and links to the conversations behind each phase. Explore a shorter period,
  revise suggested labels and save the view.
  [Follow a project's phases](themes.md#follow-a-projects-phases)
- **Repeated instructions** finds exact repeated requests. Optional model
  assistance groups related guidance and links it to supporting messages.
- **Recurring problems** uses model assistance to identify repeated issues
  with evidence from your selected history.
- **Open questions** shows recorded open questions and can use model assistance
  to look for unresolved questions in conversations.
- **Experiments** extracts recorded measurements with their source passages.

Model-assisted reports identify how many messages were inspected and whether
the selection was truncated. Review the cited passages before relying on an
interpretation. You can also ask for a SQL draft, inspect it and run it yourself.

For a repeated instruction worth keeping, **Prepare memory** creates an editable
handoff to `/mash:save-memory`. **Draft skill** lets you review and download a
`SKILL.md` file with the supporting evidence.

## Explore linked usage charts

Open **Insights → Usage** and choose a question. Start with the last 30 days,
or use **Filters** to choose dates, a project, an agent or a machine. Days are
counted in your home time zone, the one Your month uses (`[analytics]
time_zone`, or **Settings**): a period runs from midnight to midnight there,
the daily chart's bars are that zone's days, including the 23- and 25-hour
days when clocks change, and the period line names the zone, such as
"America/New_York time". Click an agent bar or an agent–machine cell to filter the view. Drag across
the daily chart to select whole days. **Inspect chart values** provides the same
choices with keyboard buttons. Clear an individual filter or use **Reset filters**
to return to the last 30 days across machines.

Use **Show conversations** to open the latest 100 conversations contributing to
the selected question. **Data and query** shows the SQL, source revisions and
coverage, service timings and query advice. Usage compiles its questions through
the same analytical builder available to Python and agent tools. History changes
clear affected results until you refresh.

| Question | Measurement |
| --- | --- |
| Prompting | User messages containing dialogue, counted by message date |
| Models | Assistant dialogue messages grouped by their recorded model, including an unknown-model category |
| Response length | Mean dialogue characters per assistant response |
| Turn duration | Mean and 95th-percentile span between a turn's recorded first and last timestamps |
| Sessions | Distribution of event spans within each chat, split after inactivity gaps longer than 30 minutes |
| Slow tools | Mean and 95th-percentile measured tool duration, grouped by project and tool |

A session is stored with its chat and belongs to the period its start falls
in: one that runs past the end of the period is counted whole in the period
it began, and one that began before the period is not counted in it. Its span
includes pauses between events. A session with one event has a zero-minute span. Turn spans can include
waiting between messages. Tool timings use recorded measurements where available.
Missing timestamps, unknown model identifiers and partial history are identified
in the results. The charts describe indexed history, with coverage depending on
what each agent recorded and which histories you indexed.

## Explore and save

A chart is one saved query or numerical analysis with its display settings.
A report, such as **Your month**, brings together written reflections, charts
and supporting evidence.

Start with the activity chart and choose a period, project or agent. From and
Through are days in the home time zone, and the activity chart's weeks begin on
Monday there; the filters name the zone. The chart
and table show the same result. Source details show which indexed machines
contributed and the revisions used for the query. Machine filters select
history within your authorized service group.

In **Explore**, inspect the schema, enter a SQL query and run it. Parameters
keep filter values separate from SQL. A small example counts conversations
by agent.

```sql
SELECT agent, count(*) AS conversations
FROM chats
GROUP BY agent
ORDER BY conversations DESC
```

Choose a chart using the returned columns, or inspect the table. A truncated
result is labelled so you can narrow the query or aggregate further. The query
is read-only and has time, memory and output limits. A query that cannot run
shows why under the editor, with the line and column it points to; see
[Query errors](#query-errors).

**Save chart** keeps the query, parameters, chart settings, collection and
refresh preference. Fixed periods retain their calendar dates. Rolling periods
move with the current date in the chosen time zone, which starts as the home
time zone Your month uses; saved Themes and project timelines use it too.
Period-aware SQL uses
`$from` for the inclusive start and `$to` for the exclusive end.

Saved chart files store definitions. Results are recomputed when you refresh or open
a chart configured to refresh on opening. Changing indexed history clears
displayed analytical results so you can request an updated view.

## Use Python

Add the package from your checkout to your own Python project.

```sh
uv add /path/to/mash/insights
```

Compose a query from named measures in a script or notebook. The Mash service
validates the request and compiles parameterized PostgreSQL SQL with SeaQuery.

```python
from mash import insights

with insights.connect() as mash:
    query = (
        mash.query()
        .measure("prompts")
        .between("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z")
        .group_by("agent")
        .share("percent", "prompts", scale=100)
        .order_by("prompts", descending=True)
    )
    inspection = query.inspect()
    print(inspection.query.sql)
    activity = query.run()
    print(activity.metadata.timing_ms)

activity.to_pandas().plot.bar(x="agent", y="prompts")
activity.save_csv("activity.csv")
```

Use `mash.builder_catalog()` for discoverable definitions, fields, units and worked
examples. Builder methods return independent queries. Connection scope and
query scope intersect, and dates include the start and exclude the end.
`query.run()` returns the usual result with additional
`metadata.timing_ms` and `metadata.advice`. Continue using `mash.sql(sql,
params=...)` for queries written directly against the logical views.

Named measures cover prompts, model usage, response characters, recorded turn
spans, session counts, active time (`active_minutes`, the sessions' spans),
busy time (`busy_minutes`, time within sessions when a tool call was running),
measured tool runtimes, and shell runs by the program they ran (`shell_runs`
and `failed_runs`, grouped by `program`). Custom aggregates, per-measure
filters, time buckets, duration bins and arithmetic expressions support additional
questions. Discover valid fields for the chosen row grain before composing a
request. The [SDK reference](../insights/README.md) includes more examples.

The SDK returns data, not pictures: draw a result with any library, as above
with pandas (its plotting needs `matplotlib`). For an image file, chart the
query in the dashboard's **Explore** and use its **SVG** or **PNG** button.
Results and CSV files may include sensitive history. Choose what to share.
Add the package's `dataframes` extra to use `activity.to_pandas()`.

Use `mash.tables()` and `mash.describe("messages")` to discover the analytical
views. They cover sources, chats, messages, turns, tool calls, working sessions,
activity spans and their coverage, memories and evidence,
the history of saved memory in `memory_records`, `memory_events` and
`memory_links`, your reviews of it in `memory_reviews`, and how often it is
read in `memory_reads` and `memory_misses`. Joins use both `source_id` and the row's ID to keep machines
distinct. Timestamp columns include their time zone. Missing timestamps remain null.

`sessions` holds each chat's working sessions and `activity_spans` its busy
time, both derived when the chat is written. A session is a run of the
chat's dated messages with no gap longer than 30 minutes; it belongs to the
period its start falls in and is never cut at the period's edge. Its
`active_ms` runs from its first to its last message, `busy_ms` is the time
in it when a tool call was running, and `messages`, `turns` and `tool_calls`
count what it holds. `activity_spans` has one row per stretch of a chat's
time without overlaps: `kind` is `tool` while a tool call ran, `agent` from a
prompt you wrote to the agent's last message before your next one, and
`person` from that message to your next prompt. Spans of different chats can
overlap, so add them up per chat, or merge them again for wall-clock time.
`coverage` says how much of the selection a derived or annotated field
covers: one row per chat and `field` (`sessions`, `activity_spans`,
`programs`, `references`, `annotations`, `chapter_notes`, `topics`,
`topic_hierarchy`, `subjects`) with `state` `current`, `stale` (an
older rule derived it, or the chat changed since it was annotated, or its
topic phrases wait to be placed),
`missing` (not derived or annotated yet), or for annotations `failed` or
`excluded` (left out as written, or a chat you left out of annotation that
has no current notes). A result that reads a derived field also carries these counts in
its provenance, which the dashboard shows as one line under the chart.

In `tool_calls`, `program` is what a shell call ran: the first word of its
command once `cd`, `env`, `export`, `source`, `timeout`, `sudo`, `nice`,
`bash -c` and similar wrappers are taken away. `program_status` is
`unclassified` when the command could not be read literally, such as a loop,
and `exit_status` is the exit code its result recorded, where the agent
records one (Codex does; Claude Code does not).

```sql
SELECT t.program, count(*) AS runs,
       count(*) FILTER (WHERE t.exit_status <> 0) AS failed
FROM tool_calls t
WHERE t.program_status = 'named'
GROUP BY t.program ORDER BY runs DESC
```

The `references` view connects chats to exact pull requests, issues, commits
and files. Each row has `source_id`, `chat_id`, `message_id`, `kind`,
`repository`, `key`, `relation` and `node`. Relations distinguish `made`,
`edited`, `read` and `mentioned`; a file key is relative to the repository,
a commit key is its recorded SHA, and a GitHub key is
`github.com/owner/repo#number`. For example, find commits made in chats that
edited a particular file:

```sql
SELECT DISTINCT c.repository, c.key AS commit
FROM references f JOIN references c
  ON c.source_id = f.source_id AND c.chat_id = f.chat_id
WHERE f.kind = 'file' AND f.key = 'src/reads.rs' AND f.relation = 'edited'
  AND c.kind = 'commit' AND c.relation = 'made'
```

References keep their evidence message and follow the query's selected chats,
turns and dates. They are derived from stored history when the server starts
and whenever a chat changes, and disappear when their chat is forgotten.
Only exact identifiers are taken from supported tool results; output text is
never searched. Ambiguous bare numbers and shell file reads are skipped.

To count renamed or linked repositories as one project, group by
`project_key` and display `project_name`. Both columns are available in
`chats`, `memory_records` and `memory_misses`; the original `project` and
`repository` columns keep what was recorded. Names need not be unique.

```sql
SELECT project_key, project_name, count(*) AS chats
FROM chats
GROUP BY project_key, project_name
ORDER BY chats DESC
```

Your month and the Memory tab use these resolved projects. Linking or naming
a project changes the grouping immediately. A saved monthly reflection becomes
stale only when the change affects chats or memory that month reads.

`memories` holds the records whose quoted evidence still matches.
`memory_records` holds every saved record, with its state, review and whether
its evidence is current, so stale, superseded and withdrawn ones can be
counted too. Each record's `agent` is the agent of the chat it was saved from
and its `machine` the machine that saved it, whatever name the agent signed
it with. `memory_events` lists every save, revision, acceptance, supersession,
withdrawal, confirmation and link with its time. For example,
`SELECT agent, count(*) FROM memory_events WHERE event = 'saved' GROUP BY agent`
counts the records each agent saved.

`memory_reviews` has a row for each review you made of a record: `action` is
`keep`, `withdraw`, `holds`, `both_hold` or `still_holds`, `via` says whether
it came from the dashboard or an agent, and `applies` is true while the
reviewed revision is still the record's current one. A review never rewrites
the record, so `memory_records` keeps `state` and `review` as the agent
saved them and adds `effective_state` and `effective_review`, how the record
reads once your reviews apply; count what agents see with those.

`memory_reads` has a row each time a saved record was read: `asked` is true
when an agent or a command asked for it, and false when Mash's plugin showed
it to the agent unasked, at the start of a session or beside a file (`tool`
says which). `opened` is true when the same chat went on to look the record
up or view a message it cites. `memory_misses` has a row for each recall that
found nothing. Both come from the service's [usage log](privacy.md), so they
reach back only as far as it does, 90 days by default, and are empty when the
log is off; neither holds the words a read asked with. This counts how often
each record was asked for and shown, including the ones never read:

```sql
SELECT m.body,
       count(r.record_id) FILTER (WHERE r.asked AND r.tool <> 'dashboard') AS asked,
       count(r.record_id) FILTER (WHERE NOT r.asked) AS shown,
       max(r.read_at) AS last_read
FROM memory_records m
LEFT JOIN memory_reads r ON (r.source_id, r.record_id) = (m.source_id, m.id)
GROUP BY m.body ORDER BY asked DESC
```

Use `chats.node` or `messages.node` to group or filter by machine. For example,
`SELECT node, count(*) FROM chats GROUP BY node` counts conversations on each
machine. Continue joining chat and message identities with `source_id` and the
relevant ID.

Each operation reads current service history and returns its source identities,
revisions and coverage. Use `insights.connect(nodes=["laptop", "workstation"])`
to select machines, or omit `nodes` for the group. `mash.revision()` reads
current revisions without transferring history. Materialized results remain
usable after the connection closes.

SQL runs directly on authorized, masked PostgreSQL views. The server applies
scope, read-only execution and result limits before returning bounded rows.
The SDK uses your Mash service credential. `mash.tables()` and
`mash.describe()` expose the versioned logical schema.

### SQL access and limits

`mash.sql()` accepts one read-only query over the documented views and approved
functions. The service validates its syntax and complexity, binds parameter
values, and executes through a separate restricted PostgreSQL login. Database
views enforce the caller's authorized group and machines using transaction-bound
authorization. Queries have execution deadlines, row and byte caps, and bounded
concurrency. The structured builder uses this same execution boundary.

An authorized query can return sensitive history within its scope. Expensive
queries consume database resources until they finish or reach their limit.
Choose a scope matching the question and inspect coverage before sharing results.

### Query errors

`mash query --sql`, `query_analytics`, `mash.sql()` and Explore report a query
that cannot run as a `usage` error that is not retryable: running it unchanged
fails the same way. The message is PostgreSQL's, about the query as you wrote
it, with the line and column it points to and the database's hint:

```json
{"error":{"kind":"usage","retryable":false,"message":"column \"provider\" does not exist (line 1, column 8). chats has columns: source_id, id, agent, title, ..."}}
```

- A column that does not exist is followed by the columns of the views the
  query reads, and by the views that do have it (`created_at is a column of
  messages, turns, not of chats`) or the nearest name.
- A table or function analytics does not offer is followed by the ones it
  does, and the nearest name.
- A syntax error names what was expected and where.
- A value error, such as `division by zero` or `invalid input syntax for type
  integer: "…"`, never repeats the value.
- A query that reaches its time limit is a `query-timeout` error naming the
  limit. Narrow its period or machines, aggregate earlier, or allow it more
  time, up to 120 seconds.

A failure of the connection, the service or the database itself keeps its
retryable error. Messages never show the scope Mash wraps around the query, its
internal names or history outside your authorized group and machines.

### Query from an agent

Ask your agent to use `/mash:analyze`. It starts with
`describe_analytics_builder`, whose catalogue includes executable examples.
`inspect_analytics_query` returns generated SQL, bound values, measure meanings
and static advice. `query_analytics_builder` executes the same request and can
attach a chart. The [worked agent queries](../plugins/mash/skills/analyze/references/queries.md)
show prompting shares, agent–machine rankings, model usage, response lengths,
session distributions, slow tools and time trends.

A result with a chart carries it as `visualization`, a hint rather than a
picture: the chart `type`, the columns for `x`, `y` and `color` (the series,
or a heatmap's cell value), a suggested `title`, and `x_title` and `y_title`
with units. Any renderer can draw it from the rows. Keep the rows' order,
except that a heatmap's numeric and date axes ascend, and stack each `color`
group from zero for `stacked_bar` and `stacked_area`. The dashboard draws the
same hint. In Python, `r.visualization` holds it, so a notebook can draw with
any library:

```python
v = r.visualization
r.to_pandas().pivot(index=v.x, columns=v.color, values=v.y).plot.bar(stacked=True)
```

Agents should check truncation, missing measurements and source revisions before
answering. A request's own `limit` is not truncation: when it leaves rows out,
the result's advice includes `limit_reached`, and `truncated` reports only the
row and byte caps. `timing_ms.queue` measures admission wait. `database` includes database
session acquisition, preparation, provenance, execution and decoding. `total`
also includes compilation and excludes transport. Static
advice identifies potentially expensive operations such as exact percentiles,
text filters and session windows. Execution timings measure the completed request.

### Select history before loading it

For a project or a date range, put the selection on the connection. The service
applies it to each analytical query. The same selection applies to
later queries, themes and clusters on that connection.

```python
from mash import insights

scope = insights.AnalysisScope(
    projects=["/path/to/your/project"],
    start="2026-11-01T00:00:00Z",
    end="2026-12-01T00:00:00Z",
)

with insights.connect(scope=scope, exclude_subagents=True) as mash:
    prompts = mash.sql("""
        SELECT c.agent, count(*) AS prompts
        FROM messages m
        JOIN chats c ON c.source_id = m.source_id AND c.id = m.chat_id
        WHERE m.role = 'user'
          AND m.origin = 'person'
          AND nullif(coalesce(m.dialogue_text, m.content), '') IS NOT NULL
        GROUP BY c.agent
        ORDER BY prompts DESC
    """)

prompts.to_pandas().plot.bar(x="agent", y="prompts")
```

Use the project value recorded in `chats.project`. You can also select agents,
source IDs, or source-qualified chat or turn IDs. Dates include the start and
exclude the end. Messages with missing timestamps are excluded by date filters,
and the result reports how many were excluded. Prompt counts measure recorded
user messages containing dialogue, which can include instructions inserted by the
agent application. `coalesce(dialogue_text, content)` selects dialogue while
supporting older records whose dialogue projection is absent. An empty projection
identifies an activity-only message.

Scoped connections retain chats and turns that have selected messages. Their
original start and end times remain available. Memories are included when they
have evidence among those selected messages, and only selected evidence is
returned. The result's provenance records the scope alongside source revisions.

### Measure working sessions

Use an explicit idle threshold to split a chat into periods of recorded activity.

```python
with insights.connect(scope=scope, exclude_subagents=True) as mash:
    sessions = mash.activity_sessions(idle_minutes=30)

sessions.save_csv("working-sessions.csv")
```

Show the distribution with explicit duration ranges. Normalizing each agent's
column compares the proportion of its sessions, even when their session counts
differ.

```python
import pandas as pd

frame = sessions.to_pandas()
ranges = pd.cut(
    frame["elapsed_minutes"], [0, 5, 15, 30, 60, 120, 240, float("inf")], right=False
)
pd.crosstab(ranges, frame["agent"], normalize="columns").plot.bar(
    xlabel="Session duration in minutes", ylabel="Share of sessions"
)
```

A `histogram` chart hint, in **Explore** or from `query_analytics`, takes the
raw observations and explicit `bins` edges. Its ranges include their lower edge
and exclude their upper edge, with the last range including its upper edge.
`overflow` adds ranges below and above the edges; without it, an observation
outside them is refused. `normalize: "within_color"` shows each group's share.

Each row contains the source, chat, session number, agent, project, machine label,
first and last event times, message count and `elapsed_minutes`. A gap greater
than 30 minutes begins a new session. Chats and machines are grouped separately.
A session with one event has zero elapsed time. Missing timestamps are omitted
and reported in warnings. At 30 minutes the sessions stored with each chat
answer, each in the period its start falls in, whole; another idle time
splits only the selected messages, so a date selection clips its sessions.

For total chat span, subtract `chats.started_at` from `chats.updated_at`. That
measurement includes idle time. Turn timestamps likewise describe recorded
message boundaries. Their duration can include pauses, and `turns.closed` means
that a following turn established a boundary. Tool runtimes require explicit
execution measurements from the originating agent.

`messages.context_parent` exposes native branch ancestry by message ID within
the same source and chat: null means linear continuation, an empty string
means an explicit root, and a nonempty value names the parent. Compare that
parent with preceding messages to detect a rewind; an assistant beginning a
turn alone does not establish one.

`messages.turn_id` deliberately describes semantic turns. Empty dialogue
projections (often tool traffic) and injected instruction records have no
turn ID. To associate such activity with prior dialogue, follow its explicit
parent, or the preceding ordinal for a linear message, until reaching a
message with a turn ID. Stop at an explicit root, a missing parent or a repeated
ID. Activity before any semantic
prompt may remain unassigned. This preserves turn identities and distinguishes
a branch change from an assistant continuing work without visible text.

### Show shares and rankings

Use the prompting query above to show each agent's share. Each row represents
one category, and its numeric value determines the share.

```python
counts = prompts.to_pandas().set_index("agent")["prompts"]
counts.plot.pie(title="My recorded prompts by agent")
counts.plot.barh()
```

The `pie` and `donut` chart hints draw the same shares; their values must be
finite, nonnegative and have a positive total, one row per category. A
horizontal `bar` hint uses a numeric x and a category or date y.

### Count prompts and automated messages

A prompt is a dated user message with dialogue that you wrote. Agents also
store their own text on your side of a chat: hook output, task notifications,
messages from other sessions or from the agent that started a subagent,
scripted and scheduled prompts, and markers such as “[Request interrupted by
user]”. The `prompts` measure leaves those out and the `automated_messages`
measure counts them, so the two together cover every dated user message with
dialogue. Themes and other text selections leave automated messages out too,
and report how many they left out.

The `origin` field of `messages` says who put each message into the chat:
`person`, or for user messages an agent or program wrote, `harness`,
`notification`, `agent`, `program` or `schedule`. Group by it to see where your
user messages come from:

```python
with insights.connect(scope=scope) as mash:
    origins = mash.sql("""
        SELECT origin, count(*) AS messages
        FROM messages
        WHERE role = 'user' AND has_dialogue
        GROUP BY origin
        ORDER BY messages DESC
    """)
    split = mash.query().measure("prompts", "automated_messages").group_by("agent").run()
```

History indexed before Mash recorded origins counts as `person` until the first
`mash index` after the upgrade has read it again.

### Tell chats you opened from headless runs

The `started` field of `chats` says how a chat began: `interactive` when you
opened it in the agent's terminal, desktop, editor or phone app, `headless`
when a script or another agent started the agent without one (`codex exec`,
`codex mcp-server`, a program using Claude Code's SDK, a subagent), and
`unknown` when the agent's files do not say. `started_via` keeps the agent's
own name for it: Codex's session `source` (`cli`, `vscode`, `exec`) or Claude
Code's `entrypoint` (`cli`, `claude-desktop`, `sdk-cli`).

A headless start does not mean an agent wrote the prompts: you can type
`codex exec "..."` yourself. Claude Code runs its desktop and phone chats
through the same SDK front end as scripts, so for Claude Code the first
prompt's own record decides; an SDK chat whose first prompt says neither
stays `unknown`. Other agents record no start and read `unknown`.

```python
with insights.connect(scope=scope) as mash:
    starts = mash.sql("""
        SELECT agent, started, started_via, count(*) AS chats
        FROM chats
        GROUP BY agent, started, started_via
        ORDER BY chats DESC
    """)
```

Your month counts headless chats and places them in topics, but leaves their
prompts out of the repeated instructions and the sample Mashy reads, because
they say little about your own habits. Chats indexed before Mash recorded
starts read `unknown` until the first `mash index` after the upgrade.

### Compare tool runtimes and model usage

Tool runtimes use execution measurements recorded by the agent. Include coverage
alongside the average so you can see how many calls contributed to it. Codex
names its shell commands, file edits, web searches and image generation only by
their kind, so Mash names them `commandExecution`, `fileChange`, `webSearch`
and `imageGeneration`. Codex chats indexed before Mash recorded those names
read without one until the first `mash index` after the upgrade.

```python
with insights.connect(scope=scope, exclude_subagents=True) as mash:
    tools = mash.sql("""
        SELECT coalesce(tool_name, tool_kind, 'Unknown tool') AS tool,
               count(*) AS activities,
               count(duration_ms) AS measured,
               (avg(duration_ms) / 1000.0)::DOUBLE PRECISION AS average_seconds
        FROM tool_calls
        GROUP BY tool
        ORDER BY average_seconds DESC NULLS LAST
    """)
    models = mash.sql("""
        SELECT coalesce(model_id, 'Unknown model') AS model,
               count(*) AS messages
        FROM messages
        WHERE role = 'assistant'
          AND has_dialogue
        GROUP BY model_id
        ORDER BY messages DESC
    """)

tools.save_csv("tool-runtimes.csv")
models.to_pandas().plot.barh(x="model", y="messages")
```

`model_id` identifies the recorded response model. `requested_model_id` preserves
a separately recorded request. Model usage above counts assistant messages with
dialogue. Missing metadata stays visible as “Unknown model”.

For response verbosity, use `avg(dialogue_characters)` over assistant messages
with `has_dialogue`. The character count equals `char_length(dialogue_text)` on
the masked text. `has_dialogue` equals `btrim(dialogue_text) <> ''`. Both fields
are maintained when history changes, so these aggregates can read compact
metadata without decompressing every response. Queries that inspect the words
themselves still read the selected dialogue text.

`duration_status` identifies measured, derived, missing and ambiguous tool
runtimes. `measured` is a runtime the agent recorded. `derived` is an estimate
from the timestamps of the call's and the result's messages, for agents such
as Claude Code that record none: it has `duration_source` `message_boundaries`
and is an upper bound that includes any wait between the two messages, such as
a permission prompt. The measured tool measures and duration aggregates leave
derived durations out; the `derived_duration_ms` field reads them.
`pairing_status` describes whether the selected history contains a matched call
and result, one endpoint, or an ambiguous match. Result-only activities have
unknown tool names. Scope boundaries can leave one endpoint outside the selection.
Each runtime retains its measurement source and supporting message ID.

Previously indexed history may need reindexing to recover newly supported fields
from the agent's original files. Availability depends on what that agent recorded.

The supported agent formats provide different metadata.

| History source | Model attribution | Tool runtime evidence |
| --- | --- | --- |
| Claude Code | Recorded response model | Unknown when execution measurements are absent |
| Codex | Requested model from rollout context | Explicit app-server durations or execution timestamps |
| OpenCode | Recorded response model | Explicit execution timestamps |
| Copilot CLI | Recorded response model | Matched tool start and completion events |
| Copilot IDE | Requested and resolved response models | Recorded terminal and subagent durations |
| Cursor Agent | Unknown in the inspected native format | Explicit tool execution timestamps |
| Cursor IDE | Requested model | Explicit tool execution timestamps |
| Antigravity | Requested and generator models | Explicit tool-step execution timestamps |

Missing fields remain null, including in older imported histories. Antigravity
model identities can include a native namespaced enum value when a model name
is unavailable. Your next index refresh reprocesses available source histories
when their interpretation needs updating.

## Ask an agent

With the [Mash plugin](plugin.md) connected, ask
“Chart my conversations by agent this month” or use `/mash:analyze`. The agent
can discover the schema and run bounded queries through `describe_analytics`
and `query_analytics`, or find themes and related chats with `analyze_history`.
It returns data and a chart hint that the host draws with its own tools. Open Insights to explore the chart interactively.

For a free-form question, an agent calls `ask_history`: it gets the same
ladder and example plans, writes a plan for the question, and Mash checks and
runs it and returns the same header and what each step found, cited; the
agent writes the answer from that, and asks you before approving a budget for
reading chats. At your request it can save a question's method, list or
remove saved ones, and list the question shapes asked most often.

An agent can read [your month](#your-month), its facts and Mashy's writeup,
with `analyze_history` (`action: "reflection"`); Mashy writes it in the
dashboard.

## Remove a local runtime

```sh
uv tool uninstall mash-insights
```

Remove `[analytics].executable` from your configuration as well, so Mash uses
the service's runtime again. Your indexed conversations and the reports saved
on the service are unaffected.
