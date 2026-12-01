# The contract with the Raycast extension

The Raycast extension (`raycast/`) and Mash are separate programs, released
separately. The extension reaches people through the Raycast Store, whose
review takes days; Mash and the desktop app reach them through Mash's own
releases. Any installed extension can therefore meet any installed Mash,
older or newer, and the two cannot be fixed in one step.

What the extension needs from Mash is written down in one file,
[`raycast/contract.json`](../../raycast/contract.json), and tested from both
sides. This page says what the file holds, what each test proves, and how to
change either program without breaking installed copies of the other.

## What the contract holds

The extension does three things with Mash, and nothing else:

- **It runs the `mash` command and reads the JSON it prints.** `commands`
  lists every argument list it runs: the streamed search (every machine, or
  this machine with subagent chats), the latest chats, a message with its
  surroundings (from this machine or another), and memory (this machine, or
  the shared index page by page). `answers` lists the fields it reads from
  each answer and from an error.
- **It names itself.** `environment` is what it sets on every command:
  `MASH_CLIENT=raycast`, which the usage log records as the caller.
- **It builds `mash://` links** for the desktop app to open. `links` lists
  each form with the dashboard route it must open and the page that route
  shows.

The `codex://` and `claude://` links it also builds belong to those agents'
apps, not to Mash, and are outside this contract.

In `answers`, a path such as `results[].matches[].message_id` names a field of
every match of every result:

| Key | Meaning |
| --- | --- |
| `required` | The field must be present, with this type, wherever its path leads. The extension cannot show the row without it. |
| `optional` | The field may be absent or null; when present it has this type. |
| `values` | The only values the extension understands for the field. |
| `rows` | The list whose entries are the rows, so a test can insist on at least one. |

## What the tests prove

| Test | Runs with | Proves |
| --- | --- | --- |
| `cli/tests/raycast.rs` | Mash's CLI contract tests | `mash` accepts every listed argument list and prints every listed field with its type, against a real index with a search hit and a saved memory. |
| `raycast/src/contract.test.ts` | The extension's tests | The extension's argument lists, environment and links are exactly the listed ones, and it reads a complete row from an answer holding the listed fields and no others. |
| `desktop/src-tauri/src/links.rs` | The desktop app's tests | Every listed link becomes its listed route. |
| `dashboard/src/lib/route.test.ts` | The dashboard's tests | Every listed route opens its listed page, with its chat, machine and message. |

Together: the extension asks for nothing outside the file, and Mash provides
everything inside it. CI runs all four when the file changes
(`tools/ci_changes.py`, `desktop-check.yml`).

Two limits to know:

- The commands that read another machine need a shared index, which the test
  index has not joined. For those, the test checks that Mash accepts the
  arguments and answers with an error in the contract's shape, not the rows.
  The rows have the same shape as on this machine, which is checked.
- The tests run the current extension against the current Mash. They do not
  run an old release of one against the other; the rules below are what keeps
  old copies working.

## Changing Mash

Adding is always safe: a new command, a new flag, a new field in an answer, a
new `mash://` route. The extension ignores what it does not ask for.

Removing, renaming or retyping anything in the contract breaks extensions
already installed, even if the extension in this repository is updated in the
same change, because people get the two at different times. `cli/tests/raycast.rs`
fails when a change does this. Do not edit the contract to make it pass.
Instead:

1. Add the new form beside the old one, and keep both working.
2. Change the extension to use the new form and the contract to list it, and
   publish the extension.
3. Remove the old form from Mash only after the Store's version has been out
   long enough that installed extensions have updated, and say so in the
   release notes of the Mash version that removes it.

A value the extension matches on (`values`) follows the same rule in reverse:
Mash giving a new value is a change the extension must be taught first.

## Changing the extension

When the extension needs something new from Mash (another command, flag or
field), add it to `raycast/contract.json` in the same change;
`contract.test.ts` fails until it is listed, and `cli/tests/raycast.rs` then
checks that Mash provides it.

A new need also means the extension stops working with Mash versions that
lack it. Either keep the extension working without the new field (list it as
`optional`), or say in the extension's changelog which Mash version it needs.
An answer the extension cannot read already tells the reader to check that
Mash is up to date.
