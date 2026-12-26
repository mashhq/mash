# Search from the terminal

Ragabond searches your [saved coding-agent conversations](supported-agents.md) in
the configured service, across the machines in your group.
Search covers what you and your agent wrote. Open the transcript to read tool
calls and their output.

Use the [dashboard to find and read a chat](dashboard.md#find-and-read-a-chat),
or [ask a connected agent](agents.md#try-it). The examples below use the
terminal.

## Your first search

After [connecting your histories](installation.md#connect-your-histories), try a
distinctive word, filename, or identifier from a chat. This example limits the
output to three results.

```bash
mash search 'authentication token' --limit 3
```

The JSON groups results by chat, best match first. Look for the `title` of the
chat and the `snippet` of the matching message. Copy that message’s
`lookup.view.id` and use it in place of `MESSAGE_ID` to read it in context.

```bash
mash view MESSAGE_ID --context 3
```

<details>
<summary>Example search result</summary>

```json
{
  "results": [
    {
      "chat_id": "01a1a77a-8105-7cf1-849b-37524f39e223",
      "provider": "codex",
      "title": "Add token authentication to the dashboard",
      "project": "/home/you/project",
      "matches": [
        {
          "lookup": { "view": { "id": "709e029507a46e56c1e1cf40" } },
          "role": "assistant",
          "snippet": "It's an authentication gate: the dashboard asks for a token…"
        }
      ]
    }
  ],
  "next_offset": null
}
```

</details>

A match in a long chat can also carry `chapter`: which of the chat's
chapters (the places it moved on) the message is in, as `number` of
`count`, with the chapter's first message (`message_id`) and when it started
(`started_at`, milliseconds since the epoch). `title` is present when the
chat was annotated, for example with [**Summarize**](bondito.md#summarize-a-chat)
in the dashboard.
Search never works out chapters itself, so it stays fast: a match has one
only when that chat's chapters were read recently, for example by opening the
chat in the dashboard or with `mash view`, and the chat has not changed since.

Search uses the last index. If a conversation you expected is missing,
[check whether it was indexed and how to search for it](find-missing-chat.md).

## Read the original messages

`MESSAGE_ID` is a `lookup.view.id` from a search or `list-chats` result.
`--context 3` adds up to three messages before and after it. An ID that
matches no message fails with `not-found`. A chat ID is not accepted either;
that error names the chat's first message ID to use instead.

The output gives the message's `chat_id`, the chat's
`message_count`, the `messages` themselves, and how many messages come before
and after them (`omitted_before`, `omitted_after`). When some are left out, a
`notice` says so; raise `--context` to read more.

A result from another machine also has `lookup.view.shared`, the ID of the
source machine. Pass it with `--node` to identify that machine in the service.

```bash
mash view MESSAGE_ID --node NODE_ID --context 3
```

## Search in other languages

Use word search with the spelling from the original chat. For examples
and tips for Chinese or Japanese, see [searching chats in other languages](search-languages.md).
Search by meaning uses English models and works best for English chat text.

## Find chats by a pull request, issue, commit or file

```bash
mash list-chats --reference-kind pull-request --reference-key 'example/atlas#42'
mash list-chats --reference-kind issue --reference-key 'https://github.com/example/atlas/issues/8'
mash list-chats --reference-kind commit --reference-key abc1234
mash list-chats --reference-kind file --reference-key reads.rs --project example/atlas
```

Each matching chat includes `references`, naming the message and whether the
identifier was `made`, `edited`, `read` or `mentioned`. Commit filters accept
7–40 hexadecimal characters and match the start of a recorded SHA. File
filters match a whole path suffix: `reads.rs` finds `src/reads.rs`, and
`src/reads.rs` narrows it further. Use `--project` to distinguish repositories.

These lookups need no models or search index. Ragabond takes only exact
identifiers, never guesses:

- **Pull requests and issues**: GitHub URLs in dialogue, in commands and
  in a command's output (an output listing more than five is skipped), and
  `gh pr view 42`-style commands in a GitHub checkout. Bare `#42` is skipped.
  The URL `gh pr create` or `gh issue create` prints is `made`.
- **Commits**: a SHA in dialogue right after words such as "committed",
  "pushed" or "landed as"; and, as `made`, the `[branch abc1234] subject`
  line `git commit` prints, or for `git commit -q`, the one commit a
  following `&& git log --oneline -1` or `git rev-parse HEAD` prints.
- **Files**: paths in edit and read tools, made relative to the checkout
  they are in. A checkout is known from what indexing recorded with Git for
  this chat or another chat on the same machine; worktrees count as their
  main checkout, including Claude Code's `.claude/worktrees`. A path in a
  folder no chat recorded, such as a worktree removed before any chat
  started in it, is left out. Shell file reads are skipped.

Tool output text remains outside search. Existing stored chats gain
references when the upgraded Ragabond server starts; no reindex is needed. A
missing reference is not proof that a chat did not touch the item.

## Find a chat by title

```bash
mash list-chats --title-contains 'authentication' --limit 10
```

This lists chats without searching their messages, so it works without models
or a working search index. A chat's title is its first message, or for a named
Claude Code session, that name. A new name appears the next time the session
is indexed.

Each chat carries `lookup.view.id` for its first message, so you can start
reading from the top:

```bash
mash view FIRST_MESSAGE_ID --context 10
```

To search within one chat, pass its `chat_id` and ask for individual messages
rather than chats:

```bash
mash search 'token' --chat CHAT_ID --unit messages
```

## Narrow the results

| I remember… | Example |
| --- | --- |
| The agent | `mash search 'authentication' --provider codex` |
| Roughly when | `mash search 'authentication' --days 7` |
| A date range | `mash search 'authentication' --after 2026-10-01 --before 2026-11-01` |
| The project | `mash search 'authentication' --project owner/repo` |
| The exact directory | `mash search 'authentication' --project /absolute/path/to/project` |
| The exact repository address | `mash search 'authentication' --repository https://github.com/owner/repo.git` |
| Something I said | `mash search 'authentication' --role user` |
| The exact spelling | `mash search 'auth_token' --match-mode strict` |
| The exact phrase | `mash search '"rotate the logs"'` |

Chats your agents started as subagents for their own subtasks are left out,
so results are your own conversations. Add `--include-subagents` to search
them too; a search that names chats with `--chat` searches those chats
whatever they are.

Different filters combine: a result must satisfy all of them. Repeat one flag
to accept alternatives, such as `--provider codex --provider claude-code`.

`--project` names a project by its repository address in any spelling
(`owner/repo`, `github.com/owner/repo` or the clone address), by its name, or,
for a project without a repository, by `machine:/folder`. It finds the
project's chats under every address and folder it is known by: before a
rename, in its Git worktrees, and in folders [joined to it](records.md#projects-renamed-repositories-worktrees-and-moved-folders).
Each result's `project_key` and `project_name` say which project a chat belongs
to. `list-chats --project` selects chats the same way.

An absolute folder given to `--project` matches that working directory alone,
and `--repository` matches the recorded address exactly. Copy either from the
`project` or `repository` field of a `list-chats` or search result.

`--after` and `--before` accept a date (taken as UTC midnight) or an RFC3339
timestamp. `--after` includes the boundary; `--before` excludes it. On
`list-chats`, the same two flags filter by chat activity and also take an age,
such as `3d` or `12h`.

Search requires a reachable Ragabond service and ready Qdrant search data.
`mash status` reports readiness and `mash doctor` names a failing dependency
and its repair.

## Search by meaning

Ragabond searches by word without any models by default. Pass `--intent exact-mention`
to choose word search explicitly if your configuration sets a different
[default](configuration.md#search-defaults).

Once [semantic search is enabled](indexing.md#enable-semantic-search), describe
what you remember in your own words:

```bash
mash search 'why did we choose a separate database' --intent related-discussion
```

Semantic queries currently need English.

Choose the intent by what you remember:

| | `exact-mention` | `related-discussion` |
| --- | --- | --- |
| Use for | Words, identifiers, filenames, error text | A question or idea whose wording may differ |
| Needs models | No | Yes |
| Several words | Each must appear in the message, in any order | Need not appear at all |

Word search matches the words themselves, so “log rotation” won't find “rotate
the application logs”; try “rotate”, or search by meaning. A single term such
as `auth_token` or `voyage-code-4` matches as written, not as separate words.
By default a word also matches as a prefix and tolerates small typos;
`--match-mode strict` requires the exact spelling.

## Search for an exact phrase

Put double quotes around the query, inside the shell's own quotes:

```bash
mash search '"rotate the logs"'
```

A quoted query matches as one phrase with exact spelling, not as independent
words scattered through a message. If it finds nothing, remove the quotes.

<span id="more-results-and-local-only-searches"></span>

## More results and machine filters

A page holds 20 results unless you set `--limit`. For the next page, repeat the
same command with `--offset` set to the returned `next_offset`; stop when it is
null.

`--sort recent` puts the newest results first within each page of relevant
results. For a chronological list of chats, use `list-chats` instead.

Use `--node MACHINE` to search one machine's retained history.
`--local` selects this computer's machine identity in the same service.
[Search across your machines](search-across-machines.md#search-from-the-terminal)

`--live` is for tools that search as you type, such as the dashboard's search
box and launchers: it answers in a fraction of a second, searches only this
computer, matches by words (each also as the start of a longer word) and
returns at most 20 chats. Run the search without it to match an identifier as
written, include other machines or page through more results.

`--stream` prints the completed service search as a JSON-lines update.
Choose whose history with `--scope local`, `--scope all` (the default) or
`--scope node:<machine>`. Add `--live` for quick word matches while typing.

```sh
mash search "invoice exports" --live --stream
```

The service reports connection or readiness failures explicitly.

If results are missing or stale, start with [troubleshooting](troubleshooting.md).
For other commands, see [useful commands](cli.md).
