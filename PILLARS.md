# Mash product pillars

What Mash is for. Every feature should serve at least one pillar; a feature
that serves none is a candidate to freeze or remove. Settled by James on
2026-12-17. Change this file deliberately, not as a side effect of other work.

## 1. Portable, unified history

Mash ingests agent chat histories from many providers (Claude Code, Codex,
OpenCode, GitHub Copilot, Cursor, Antigravity, and others through the exporter
SDK) into one history behind one query interface, so you take your knowledge
with you wherever you go: across agents, machines and sessions.

Memory and search are part of this pillar: search across every conversation,
by meaning and by words, and a memory of decisions, preferences and notes that
cites the messages it rests on and follows you into new sessions. This covers
carrying context from one agent or machine to the next, recalling what you
solved before, and not repeating decisions and corrections to your agents.

Every source arrives through one connector framework. Mash ships six agent
connectors by default and discovers them from their manifests, the same way it
discovers connectors people install. Each connector runs in its own supervised
process, speaks one batched protocol, and can be installed, updated and restarted
without a Mash release. Connector authors can use their language's ecosystem.
Mash owns checkpoints, diffing, uploads, masking and `forget`.
Connectors can be viewed and managed from the dashboard: their health, what
they last read, their errors, and installing, updating, enabling, disabling
or restarting them, behind the same sign-in and origin rules as other
dashboard changes.

Attachments are part of that history and easy to find: the images, PDFs and
files shared in chats can be browsed in one place in the dashboard, previewed
where possible, and opened in the chat they came from. Their contents, such as
the text inside a PDF, become searchable too, extracted on the person's own
service and masked like dialogue.

## 2. Understanding how you and your team use agents

Analytics and BI over agent history, so you can see how you and your team work
with agents and make data-informed improvements to agent workflows: measures,
SQL, saved charts, reflections (Your month), cost and comparisons of agents
and models. Never score, rank or compare people.

It answers questions about cost by cause, not just totals: for example, what
sorts of issues have been causing the most token usage, joining spend per
session and turn to what the work was about (topics, goals, friction, the
errors and retries along the way).

Visualization belongs here, surfaced through the dashboard and an MCP App.

## 3. Fast, efficient answers over your data

Questions about your history come back quickly and cheaply. How the data is
stored (PostgreSQL tables, analytics views, the entity graph, Qdrant) is an
implementation detail: a stored form earns its place by a query that would be
too slow without it, and goes when nothing needs it.

## 4. Tuned to downstream use cases

Mash is shaped by what people build on it, for example:

- reusable agent skills from your habits and preferences;
- interactive charts and timelines to embed in presentations;
- summaries of what you did, for a resume or a status report;
- provenance: which conversation produced a commit or pull request, and why.
- a codebase's architecture diagram, worked out from history: the components
  and files agents worked on, how they relate, and the decisions behind them.

## 5. Observability and debugging

Mash's history is live. Its normalized events can be hooked into and forwarded
to other systems: as telemetry over OTLP to OpenTelemetry collectors, Datadog,
Elastic APM and similar backends; as documents to search engines such as
Elasticsearch or OpenSearch; or to webhooks and local commands. Forwarding is
opt-in and metadata-only unless message text is explicitly enabled, masked,
with the plain statement that `forget` cannot recall what was already sent.

The same history explains agent work after the fact: where an agent went wrong
while working on a project, and why. Mash sees what off-the-shelf agents
actually did, across sessions, machines and agents, with no instrumentation:
a task's trajectory with its failing tool calls, retries, corrections and
reverts; the first point where things went wrong; loops and thrashing; claims
that the tool output contradicts; and what the detour cost. It compares agents
and approaches, never people.

## 6. Trust and privacy

Agent history is sensitive, and every pillar rests on this one:

- output masking, and `forget` reaching every stored form;
- query text never leaving the service;
- local-first by default; remote and shared use is a choice;
- model use only when the person opts in, and never retried behind their back;
- never scoring, ranking or comparing people.
