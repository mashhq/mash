---
name: status
description: Check in plain language whether Mash is healthy and up to date. Use when the person runs /mash:status, or asks whether Mash is working, indexed, current or connected, or why a recent chat is missing from search.
---

# Check that Mash is working

The person wants to know whether Mash is ready and current, and what to do
if it is not. Report in plain words; do not paste JSON unless asked. Hosts
may prefix the tool names.

## Check

1. Call the `status` tool. It reports service readiness, the search index and
   each machine's last upload. Readiness does not prove that every chat is indexed or that
   the query models are installed; report what the fields say.
2. Run `mash status --installation` in a terminal for the agent
   connections: the tool alone does not report whether each agent has the
   Mash tools and the plugin.

If the tool cannot be called at all, say that Mash's tools are not reachable
from this agent and give the `mash status --installation` result alone.
If the Mash executable is also missing, explain that the plugin can be
installed by itself. Offer the plugin's `setup` skill or
https://ragabond.ai/installation/ as the next step.

## Report

Lead with one line: working, or the one thing that is wrong. Then only what
applies:

- **Search:** ready or not; whether meaning-based search is available or
  only word search.
- **Index:** how many chats, and how current.
- **Agents:** for each connected agent, fully connected, tools only, or not
  connected.
- **Other machines** with each machine's last upload and any pending uploads.
- **Next step:** the single action that fixes the first problem, taken from
  the `next_action` and `recommended_action` fields.

When a recent chat is missing, check its machine's last upload and whether
automatic indexing is configured. The session-start hook runs a throttled
catch-up, while an explicitly enabled `index --watch` watches for changes.

## Fixing things

Offer the fix and wait for a yes before running it:

- index out of date: the `index` tool, then check again
- an agent's plugin is stale or missing: the command `next_action` gives

Model installation and service changes require an explicit setup or repair
request. Use the returned action or the service installation guide and explain
its effect. Keep this check read-only.
