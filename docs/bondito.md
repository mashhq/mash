# Ask Bondito

Agents can also [ask Bondito through MCP](mcp.md#ask-bondito-from-an-mcp-client).

Bondito is an optional assistant in the dashboard. Use it to find decisions
in past chats, check where work stopped, or explain a passage you’re reading.
It uses a model service and API key you provide. [Set up Bondito](#set-up-bondito).

## Ask your first question

Open the dashboard and select the Bondito circle in the bottom-right corner.
Type a question and choose **Send**. Try “What did I work on yesterday?” or
“What did we decide about the restart test?” On a transcript page, try
“Summarise this chat.”

For questions about your habits, where work got stuck or the choices you
made, Bondito reads the [notes](insights.md#annotate-chats) a model already
wrote of your chats and their chapters, and says how many of the period's chats
they cover. For time spent, it reads measured sessions and tool activity; it
calls the time a program such as `cargo` ran a stand-in for what that program
does. Bondito chooses its lookups directly, reads their results in the same
conversation, and answers with links to the supporting messages. It can
search and read bounded excerpts of chats when notes are not enough.

Try “Why did we choose this, and what changed afterward?” Bondito can look
up saved rationale and cite the messages behind a decision, then trace
later file, commit, issue, and pull request references from that message.
It distinguishes recorded edits and creations from reads and mentions.
For a failing command, it can read the recorded status and exit code and
link to the evidence in the transcript.

While a lookup runs, Bondito shows **Searching your history…**. Its answer
appears as it is written. Choose **Stop** to end a pending answer.

“Yesterday” and other dates use your browser’s clock. For a period such as
last week, Bondito looks at messages from that period. If it reads only part
of a long chat, check what the answer covers and ask a narrower question
to go further.

Include a project in the question to narrow a search or activity report.
Try “What did I work on in Atlas last week?”

For a catch-up or a standup, ask “What changed in Atlas since Friday?”
Bondito can bring together recent conversations, saved decisions, recorded
failures, and explicit handoffs. Ask about a particular decision to follow
later discussion, recorded supersessions, and related repository references.
Check the source before treating a PR mention as evidence of a release.

Try “What keeps failing in our Windows CI work?” for counts and examples of
repeated tool failures, or “Compare this month with last month” for recorded
activity, measured sessions, and failures across two periods. Topic notes
and measured time depend on what was recorded. Bondito includes coverage and
links so you can check what went into the comparison.

Choose a suggested follow-up or type your own. Use **Stop** to end an answer
in progress. On a wide screen, drag the top bar to move the panel and
double-click the bar to reset its position. On a phone, the panel fills the
screen.

## Follow sources

Open a chat or memory named in the answer to check its source. A link to a
specific message opens the transcript at that message. Quotes show who said
them and when.

Project, agent, and machine links open their pages in the dashboard. If an
answer offers **See all**, it opens the full search for the same words.
A command in an answer, such as `mash index`, has a **Copy** button so you
can run it yourself.

Bondito also reads built-in Ragabond guides and reports things like whether search
is ready or when your other machines last synced. A guide it names opens
on this site. Bondito’s tools are read-only.

## Write your month

Open **Insights → Your month** and Bondito writes the month by itself when
nothing is written yet: its topics, where you work well, one thing to try and
questions to consider, each quoting your messages. It may read up to ten chats
or searches first. If its draft doesn't pass Ragabond's checks it gets one
correction; if it still fails, nothing is saved and **Try again** writes it
anew. Like every summary Bondito writes, a month calls you "the person" (they,
them): a section that names anyone's gender is sent back for that correction. A month whose chats changed keeps its writeup with **Write again**.
`reflection_model` in [the configuration](configuration.md#the-dashboard-assistant)
lets a stronger model write months. [Your month](insights.md#your-month)

## Summarize a chat

Where the Ragabond service [annotates chats](insights.md#annotate-chats), a long
chat offers **Summarize** above **Where it moved on** in the side panel. It
shows what annotating that one chat would send and cost; confirm, and the
service notes each chapter and writes the chat's notes, a short summary and a
title and one line for each of its [chapters](dashboard.md#find-and-read-a-chat),
within your monthly limit. A summary, chapter title or line that names
anyone's gender rather than "the person" (they, them) is sent back for
correction. What passes Ragabond's checks is kept with the chat, so
every dashboard, **Notes on this chat** and your agent's `view` show it until
the chat changes those chapters. Without annotation, Summarize isn't offered.
[Find and read a chat](dashboard.md#find-and-read-a-chat)

## Ask about a passage

Select text in a transcript and choose **Ask Bondito**. The selection appears
under **About this passage**. Try “Was this changed later?”

The passage and the chat it came from go with each question while the
passage is pinned. Use **Remove** beside it to ask about something else.
When you leave a transcript, follow-up questions can still use the last
chat you asked about. Start a new Bondito conversation to clear that context.

## Set up Bondito

Open the dashboard’s **settings**. Under **assistant**, choose a model
service (OpenRouter, Anthropic, or another service that speaks the OpenAI
chat format), paste its API key, and select **Turn on Bondito**. The key is
saved on that computer, readable only by you, and is never shown again; run
`mash services start` so the Ragabond service there takes it up. The service makes
every one of Bondito's requests with that key; the dashboard has no key of its
own. Use **Replace the API key** there to change it. With a shared server, its
operator configures `[assistant]` in the server's configuration instead
([details](../deployment/compose/README.md#bondito)).

Bondito works from the dashboard on that computer, or from a dashboard started
with a services configuration. You can also set it up in the configuration
file: see [the model service and API key instructions](configuration.md#the-dashboard-assistant).

To change the model later, open **settings**, choose a model from that
service, select **Save to file**, and run `mash services start`. If the service doesn’t list its models,
type the name it uses. **Your month's model** beside it writes your months;
left empty, Bondito's model writes them.

## Turn Bondito off

In the dashboard’s **settings**, switch **Bondito** off and choose **Save to file**.
You can also set `enabled = false` in the
[`[assistant]` configuration](configuration.md#the-dashboard-assistant).

## What Bondito sends

Your question, recent turns from the conversation with Bondito, any passage
you’ve pinned, and the chat text and memories Bondito looks up go to your
configured model service. A failure lookup sends structured metadata such as
the tool and exit status, dialogue excerpts, and citations. A change trace
sends the recorded artifact identifiers, relations, and citations. Raw tool
output stays in the archive. Writing a month sends its measured facts, its
chat titles and first prompts, a bounded sample of its messages and what up
to ten lookups read. **Summarize** annotates that one chat, and sends what
[annotation sends](insights.md#annotate-chats), only after you confirm its
estimate. Pressing **Answer** on a report question sends the question and
the evidence its model requests, including notes, counts and chat excerpts.
By default, Ragabond
masks recognizable credentials in lookup results and excerpts. [When history can leave your machine](privacy.md#when-history-can-leave-your-machine).

Ragabond keeps your Bondito conversation in the current tab while you move between
dashboard pages. Reloading or closing the tab clears it. Choose **Start over**
to clear it in place. The conversation stays out of your indexed chat history.

## Troubleshoot Bondito

If the Bondito circle is missing, check that `[assistant]` is configured,
Bondito is enabled, and the API key is saved, then run `mash services start`:
the Ragabond service makes Bondito's requests with the key, and takes up a change
when it starts. With a shared server, its `[assistant]` table must name your
group. If Bondito can’t find a recent conversation, first see whether it
appears in the dashboard’s [chat search](dashboard.md#find-and-read-a-chat).

For more detail on an answer that fails or misses the point, start the
dashboard with `MASH_TRACE=1` in its environment, then ask again. Bondito’s
trace entries record which lookups ran, how much they returned, model timing,
token counts, and why the answer stopped. The trace leaves out the text of
questions, answers, and history.
