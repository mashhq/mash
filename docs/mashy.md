# Ask Mashy

Mashy is an optional assistant in the dashboard. Use it to find decisions
in past chats, check where work stopped, or explain a passage you’re reading.
It uses a model service and API key you provide. [Set up Mashy](#set-up-mashy).

## Ask your first question

Open the dashboard and select the Mashy circle in the bottom-right corner.
Type a question and choose **Send**. Try “What did I work on yesterday?” or
“What did we decide about the restart test?” On a transcript page, try
“Summarise this chat.”

For questions about your habits, where work got stuck or the choices you
made, Mashy reads the [notes](insights.md#annotate-chats) a model already
wrote of your chats and their chapters, and says how many of the period's chats
they cover. For time spent, it reads measured sessions and tool activity; it
calls the time a program such as `cargo` ran a stand-in for what that program
does. For a question that needs several of these, Mashy asks the
[question ladder](insights.md#ask-your-own-question) and answers with the
same header: how it read the question, how each piece was made, what its
model work was estimated to take and what it cost. From Mashy, chats themselves are never read by a model; when that is
needed, add the question to a report to approve a budget.

“Yesterday” and other dates use your browser’s clock. For a period such as
last week, Mashy looks at messages from that period. If it reads only part
of a long chat, check what the answer covers and ask a narrower question
to go further.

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

Mashy also reads built-in Mash guides and reports things like whether search
is ready or when your other machines last synced. A guide it names opens
on this site. Mashy’s tools are read-only.

## Write your month

Open **Insights → Your month** and Mashy writes the month by itself when
nothing is written yet: its topics, where you work well, one thing to try and
questions to consider, each quoting your messages. It may read up to ten chats
or searches first. If its draft doesn't pass Mash's checks it gets one
correction; if it still fails, nothing is saved and **Try again** writes it
anew. A month whose chats changed keeps its writeup with **Write again**.
`reflection_model` in [the configuration](configuration.md#the-dashboard-assistant)
lets a stronger model write months. [Your month](insights.md#your-month)

## Summarize a chat

In a long chat, choose **Summarize** above **Where it moved on** in the side
panel. Mashy writes a short summary of the chat and names each of its
[chapters](dashboard.md#find-and-read-a-chat) with a title and one line. It reads only
that chat's chapter excerpts and asks nothing else. Mash checks the answer,
allows one correction, and keeps nothing that still fails. What passes is kept
with the chat, so every dashboard and your agent's `view` show it until the
chat changes those chapters. [Find and read a chat](dashboard.md#find-and-read-a-chat)

Where the Mash service [annotates chats](insights.md#annotate-chats),
Summarize is its work instead: the service notes each chapter and writes the
chat's notes, summary and titles with its own model service, within your
monthly limit, and **Notes on this chat** shows the same notes.

## Ask about a passage

Select text in a transcript and choose **Ask Mashy**. The selection appears
under **About this passage**. Try “Was this changed later?”

The passage goes with each question while it’s pinned. Use **Remove** beside
the passage to ask about something else.

## Set up Mashy

Open the dashboard’s **settings**. Under **assistant**, choose a model
service (OpenRouter, Anthropic, or another service that speaks the OpenAI
chat format), paste its API key, and select **Turn on Mashy**. The key is
saved on the computer running the dashboard, readable only by you, and is
never shown again. Use **Replace the API key** there to change it.

Mashy works from the dashboard on that computer, or from a dashboard started
with a services configuration. You can also set it up in the configuration
file: see [the model service and API key instructions](configuration.md#the-dashboard-assistant).

To change the model later, open **settings**, choose a model from that
service, select **Save to file**, and run `mash services start`. If the service doesn’t list its models,
type the name it uses. **Your month's model** beside it writes your months;
left empty, Mashy's model writes them.

## Turn Mashy off

In the dashboard’s **settings**, switch **Mashy** off and choose **Save to file**.
You can also set `enabled = false` in the
[`[assistant]` configuration](configuration.md#the-dashboard-assistant).

## What Mashy sends

Your question, recent turns from the conversation with Mashy, any passage
you’ve pinned, and the chat text and memories Mashy looks up go to your
configured model service. Writing a month sends its measured facts, its
chat titles and first prompts, a bounded sample of its messages and what up
to ten lookups read. **Summarize** sends that chat's title-less chapters as
excerpts: for each chapter, the first few lines of its dialogue, starting with
the request that opened it, and for a long chapter its last two lines, with no
tool calls or tool output, each line cut short, plus the names already written
for its other chapters. It sends nothing until you press it. Answering a report's own question
sends the question and what Mash's steps found (notes, counts, groups), and
the notes and lines of chats only after you approve a budget for reading them. By default, Mash
masks recognizable credentials in lookup results and excerpts. [When history can leave your machine](privacy.md#when-history-can-leave-your-machine).

Mash keeps your Mashy conversation in the current tab while you move between
dashboard pages. Reloading or closing the tab clears it. Choose **Start over**
to clear it in place. The conversation stays out of your indexed chat history.

## Troubleshoot Mashy

If the Mashy circle is missing, check that `[assistant]` is configured,
Mashy is enabled, and the API key is saved, then run `mash services start`:
the Mash service makes Mashy's requests with the key, and takes up a change
when it starts. With a shared server, its `[assistant]` table must name your
group. If Mashy can’t find a recent conversation, first see whether it
appears in the dashboard’s [chat search](dashboard.md#find-and-read-a-chat).

For more detail on an answer that fails or misses the point, start the
dashboard with `MASH_TRACE=1` in its environment, then ask again. Mashy’s
trace entries record which lookups ran, how much they returned, model timing,
token counts, and why the answer stopped. The trace leaves out the text of
questions, answers, and history.
