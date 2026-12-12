---
name: save-memory
description: Save a decision, preference or factual note to Mash memory. Use when the person runs /mash:save-memory, says "remember this", "save this to Mash", "note that" or "make a note", or asks to keep something for later sessions.
---

# Save to Mash memory

The person wants one thing kept for later sessions. Save it now with Mash's
`record` tool; hosts may prefix the tool names.

## What to save

Whatever follows the command. With nothing after it, save the most recent
thing the person decided, stated as a preference, corrected or asked you to
note in this conversation, and say which one you chose. If nothing in the
conversation qualifies, ask what to remember instead of inventing something.

Write it as one statement that will make sense alone in a later session:
name the project, file or tool it concerns, and say what was chosen, not that
a discussion happened.

## How to save it

1. Call `help` with `tool: "record"` for the current arguments. The loaded
   skill may describe another release; live help is authoritative.
2. Call `find_record_matches` with the same scope and body you are about to
   save. It looks on every machine in the group; each match has the
   `node_id` that saved it. If a record already says it, tell the person and
   stop. If one says something that this replaces and was saved on this
   machine, supersede that record instead of adding a second one. If it was
   saved on another machine, ask "Does this replace …?" and, on yes, save
   this one and then review the old one (step 5).
3. Call `record` with:
   - the scope and `session_id` from the Mash note at the start of this
     session (repository scope inside a repository, personal scope for
     something about the person across projects);
   - a kind that fits:
     - `decision` for a choice the person made or confirmed;
     - `preference` for how they like things done, including a correction
       to how you work;
     - `note` for anything else they want kept, such as where something
       runs, a date, a name or a fact about the project. A note has only a
       state (`active`) and no other kind fields. Save a factual note only
       when requested; notes are always established, never candidates.
   - `evidence`: the person's exact words from this conversation as the
     quote, with purpose `endorsement`. The quote is checked against this
     session's transcript, so copy it exactly, typos included.
   - review `established`, because the person asked for it directly;
   - `icon`: the one name from the tool's list of topic icons that best says
     what the record is about (`rocket` for a deploy rule, `key` for sign-in,
     `test-tube` for tests). It only helps the person scan their memory in
     the dashboard: pick quickly, use a name exactly as listed, and leave it
     out rather than ask.
4. If the save fails, say so with the error. Retry once on `index-busy`.
   Never report something as saved that was not.
5. The answer may list `may_conflict`: records on any machine about the same
   subject that may say something different, each with a `note` such as
   `This may conflict with "…" (2026-12-01, desktop).` Show each note and
   ask whether the new record replaces it or both hold. Never decide
   yourself, and never link them. Settle the answer with `record` and
   `action: "review"`, citing the person's reply as the one `evidence`:
   - replaces it: `decision: "holds"` on the record you saved, with the
     other as `target` (its `id`, `revision` and `node_id`); if Mash refuses
     because the other is a candidate, review the other with `decision:
     "withdraw"` instead;
   - both hold: `decision: "both_hold"`, with the other as `target`.
   If they are unsure, leave both; the pair waits in `/mash:review-memory`.

## Afterwards

Confirm in one line: the statement as saved and its scope, and what was
settled about a possible conflict. Do not paste IDs unless asked. Do not save anything else the person did not ask for.

Never save credentials, tokens or other secrets, even on request: say why and
offer to save a note about where the secret is kept instead.

Use `/mash:show-memory` to inspect saved records and `/mash:history` to find
past conversations.
