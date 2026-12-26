# Mash for Raycast

Search your coding agents' chats from Raycast, as you type: Claude Code,
Codex, GitHub Copilot, Cursor, OpenCode and Antigravity, on this Mac and on
your other machines.

![Search Mash: a search for “customers” lists three matching chats under Today and This week, each with its agent's logo, project and age](media/search.png)

## Set up

1. [Install Mash](https://ragabond.ai/installation/) and run `mash init`. It
   finds the chats your agents saved and indexes them on your Mac.
2. Install this extension from the
   [Raycast Store](https://www.raycast.com/james_ko/mash).
3. Open Raycast and run **Search Mash**. You can type your search right
   after the command's name.

The extension finds `mash` where the install script, Homebrew,
cargo-binstall, mise or the Mash desktop app put it. If yours is somewhere
else, choose it under **Mash Executable** in the extension's preferences.

## Search Mash

Before you type, it lists your latest chats. As you type, it lists the chats
that match, grouped **Today**, **This week** and **Earlier**. Each row shows
the chat's agent, project and age, and names the machine when it is not this
one.

The dropdown beside the search field chooses **Chats** or **Messages**, and
**All machines** or **This machine**. Results appear as each machine answers.
A chat found by meaning and not by its words is tagged **by meaning**.

Press ⌘Y for the glance: the message that matched, with the one before and
after it, without leaving Raycast.

![The glance beside the list: your message with “customers” in bold, Claude Code's answer, and the chat's agent, project, machine and age](media/glance.png)

| Action | Shortcut | What it does |
| --- | --- | --- |
| Open Chat in Mash | ↵ | Opens the chat at the matching message in the Mash desktop app |
| Show Glance | ⌘Y | Shows the matching message and its neighbours beside the list |
| Open in Codex, Open in Claude | ⌘O | Opens the session in its agent's own app, when that app is installed |
| Copy Resume Command | ⇧⌘R | Copies `claude --resume …` or `codex resume …` for a session on this Mac |
| Copy Link | ⇧⌘C | Copies a `mash://` link to the chat |
| Copy Passage | | Copies the passage that matched |
| List Chats, List Messages | ⌘1, ⌘2 | Switches between one row per chat and one per matching message |
| Search Everywhere | ⇧⌘F | Runs the same words in Mash's full search |

Without the [Mash desktop app](https://ragabond.ai/downloads/), ↵ copies the
resume command (or the message's ID), **Copy Link** becomes **Copy Message
ID**, and **Search Everywhere** becomes **Copy Search Command**.

Chats your agents started as subagents are left out. To include them, turn on
**Include matches in subagent chats** in the extension's preferences.

## Search Memory

Lists the decisions, preferences and notes Mash remembers from your chats,
grouped by project, newest first. Each one shows why it was recorded, when it
applies, the quote behind it and the agent that recorded it. One an agent
proposed that you have not confirmed is tagged **unconfirmed**.

![Search Memory: four decisions grouped by project, with the selected one's reason, the quote from the chat and when it was recorded](media/memory.png)

↵ opens the message it came from in the Mash desktop app. Without the app,
↵ copies the statement.

## Privacy

The extension only reads. It runs the `mash` program on your Mac and never
changes, forgets or indexes anything. Images in a chat are shown as links and
raw HTML as text, so nothing in your history loads a remote image by itself.

## If something goes wrong

The extension shows Mash's own message with the next step: try again, set
Mash's location, or open the
[troubleshooting guide](https://ragabond.ai/troubleshooting/). A machine that
does not answer is listed with **↵ to retry**. Use a current Mash release; an
older one may lack a command the extension runs.

## Development

See [CONTRIBUTING.md](https://github.com/mashhq/mash/blob/main/raycast/CONTRIBUTING.md).
