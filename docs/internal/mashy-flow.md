# Mashy from question to answer

[Architecture](architecture.md) · [Mashy user guide](../bondito.md) · [MCP contract](../mcp.md)

Follow a question about a past decision. The dashboard and MCP package the
conversation differently and meet at the same authenticated service route.

1. The [browser client](../../dashboard/src/lib/assistant.ts) sends recent
   turns to `POST /api/assistant`. The
   [dashboard route](../../crates/mash-dash/src/assistant.rs) validates the
   request, relays it with the machine credential and passes the event stream
   back to the browser. The [MCP `ask_mashy` tool](../../crates/mash-mcp/src/assistant.rs)
   requires `MASH_MCP_ALLOW_MASHY=1`. It appends the new question to the supplied
   prior turns and calls the [application core](../../app/core/assistant/questions.rs),
   which collects the stream into one structured tool result.
2. Both clients reach `POST /v1/assistant/ask`. The
   [service handler](../../crates/mash-server/src/assistant/chat.rs) selects
   the caller's group configuration and runs the conversation. The
   [model transport](../../crates/mash-server/src/assistant/model.rs) uses
   the service-held model credential and applies request and spend limits.
3. If the model asks to look up the decision, the server checks the request
   against the fixed [read-only tool list](../../crates/mash-server/src/assistant/chat/lookups.rs)
   and the question's lookup budget. It runs allowed lookups with the caller's
   scope and gives the model masked evidence. The
   [link checks](../../crates/mash-server/src/assistant/chat/links.rs) validate
   archive links in the answer against the conversation's evidence.
4. The service streams search progress and answer events. MCP returns
   `answer`, `citations` and `outcome`. With `handoff: true`, the server can
   also accept a [typed completion](../../crates/mash-server/src/assistant/chat/handoff.rs)
   with gaps for the caller to resolve. A follow-up includes prior turns
   and any new findings in the ordinary question. MCP callers can reuse the
   same `conversation_id` for provider routing. Mash stores no conversation
   under that ID.

A caller selecting a registered tool set or supplying inline caller tools uses
the authenticated `POST /v1/assistant/ask-with-tools` route. The server resolves
registrations within the authenticated group and includes the declarations in
the terminal handoff schema. A request to use one ends the model turn and
returns a typed batch to the caller. The caller owns execution and may send
bounded results as evidence on a subsequent request. The
[caller-tools module](../../crates/mash-server/src/assistant/chat/caller_tools.rs)
checks requested names against that question's declarations and masks results
before sending them to the model.

For missing evidence, start with the lookup implementation and its scope.
For an answer that ends early or a missing handoff, follow the service events
through the dashboard relay or MCP's stream collector. The
[service handoff test](../../crates/mash-server/src/assistant/chat/tests/handoff.rs)
uses a scripted provider to verify an answer with citations and a normal
follow-up with caller-supplied context.
