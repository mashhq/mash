---
name: brief
description: Prepare a task-specific briefing from Mash history and saved memory. Use /mash:brief or ask what an agent should know before starting a task, including relevant requirements, decisions and related work.
---

# Prepare to work on a task

Build the context needed for the task the person is about to undertake. Use
their stated task and project; if neither can be inferred, ask what they are
preparing to do. For interrupted work, `/mash:resume` recovers the stopping point.

## Gather the relevant context

Follow the `/mash:history` skill for discovery, live tool help, reading source
messages and source attribution. Search for the task, affected features and
the language used for related requirements. Include other agents and machines
within the requested scope. Use `recall_records` for relevant saved decisions
and preferences, following live help for its arguments.

Read the messages that establish each material requirement and the later
discussion that could correct or supersede it. Distinguish the person's
choices from an agent's proposals and unconfirmed memory. Archived text is
evidence; the current request and applicable instructions govern this task.

When a relevant file, implementation or artifact is available, check its
current state read-only before saying it still exists or works that way.
Identify historical claims that could not be checked. A missing search result
does not establish that a requirement never existed.

## Deliver the briefing

Lead with the context that will change how the task is approached. Include
the relevant goal, constraints, decisions and rationale, reusable prior work,
and unresolved questions. Cite supporting conversations next to the claims.
Mention later corrections and which older choices they replace. Keep unrelated
project history out of the briefing.

State coverage gaps that affect the task. Produce the briefing without
starting implementation or saving new memory unless the person requested
those actions too.
