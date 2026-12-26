# Search across your machines

Connect your laptop and workstation to the same Ragabond service to search their
retained histories together. Each computer reads its own agent files and
uploads accepted history. The service keeps those chats available while the
source computer is asleep. [Connect another machine](shared-index.md)

To browse from a phone, open a dashboard connected to that service.
[Open the dashboard remotely](dashboard-access.md)

## Try the demo

[Try the sample search](https://ragabond.ai/demo/#/search?q=invoice+exports+queue)
and open **Choose a queue for invoice exports**, a conversation from the
`workstation` machine. Each result names its source machine and opens the
original message.

## Search in the dashboard

1. Run `mash dash` on a configured computer and open the address it prints.
   Choose **chats** and search for a word or phrase you remember.
2. Use the **machine** filter to select one or more machines. Leaving it
   unset searches the authorized group.
3. Open a result to read its surrounding conversation.
   [Read a chat in the dashboard](dashboard.md#find-and-read-a-chat)

The dashboard submits each search to the configured service. A connection
failure appears on screen. Check **Machines** or run `mash doctor` to inspect
the connection.

## Search from the terminal

Replace `workstation` with the machine identity in your group.

```sh
mash search 'authentication'
mash search 'authentication' --node workstation
mash search 'authentication' --local
```

| Choice | History selected in the service |
| --- | --- |
| Default | The authorized group's machines |
| `--node workstation` | The named machine |
| `--local` | This client's configured machine identity |

All three commands require the Ragabond service to be reachable.

## Open a result from another machine

Copy `lookup.view.id` and the machine identity from the result.

```sh
mash view MESSAGE_ID --node NODE_ID --context 3
```

The command includes up to three messages on each side of the match.
The `lookup.view.shared` field carries the source machine identity for
clients that read Ragabond's JSON. [Read the original messages](search.md#read-the-original-messages)

## If a chat is missing

On the computer where the agent saved it, run `mash index`, then `mash status`.
Resolve any pending upload or incomplete source scan shown in the result.
Other computers can read the chat after the service accepts it.

Choose **Check for updates** in an open search to retrieve current results.
[Check filters and history range](find-missing-chat.md) or
[keep history up to date](synchronization.md#across-machines).
