# Raycast extension

Read the root guide first. Read the [CLI guide](../cli/AGENTS.md) when changing a command used by the extension.

The Raycast extension (`raycast/`) runs `mash search --live` and `mash view`
and opens chats with `mash://` links, or in their agent's own app with
`codex://` and `claude://` links; it reads only.
It is released separately through the Raycast Store, so installed copies meet
older and newer Mash: the commands it runs, the JSON fields it reads and the
`mash://` links it builds are listed in `raycast/contract.json` and tested
from both sides. Never remove, rename or retype anything listed there in one
step, and never edit the file to make a failing test pass; see
`docs/internal/raycast-contract.md`.
