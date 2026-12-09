# Uninstall Mash

Preview removal of the client resources that Mash manages. The history the
Mash service retains is never removed by `mash uninstall`: it stays in the
service's data directory or container volumes, and can be managed separately.
Your agents keep their original history files.

| What you want to do | Where to start |
| --- | --- |
| Remove the client | [Preview removal](#remove-mash-and-its-local-copy) |
| Reinstall later | [Preserve your service connection](#keep-history-for-a-reinstall) |
| Back up retained chats and memories | [Make a portable backup](backup.md#make-a-portable-backup) |
| Remove a machine's retained history | [Retire the machine](shared-index.md#remove-a-machine-or-let-a-rebuilt-one-publish-again) |

<span id="remove-mash-and-its-local-copy"></span>

## Remove the Mash client

Start with the plan.

```sh
mash uninstall
```

Read its `paths`, `kept` and `next` sections. Close dashboards, watchers and
connected agents before applying removal.

```sh
mash uninstall --yes
```

The command removes the managed resources listed in the plan, such as client
settings, tokens, usage logs, downloaded models, agent connections and installed
user services. Mash uses the agent's own commands to remove integrations where
available. Cursor's Mash entry and local plugin directory are removed directly.

Restart agents after their Mash connection is removed. If a step fails, follow
its reported repair and rerun with the same options. The result names how to
remove the executable using your installation method, under `binary.remove`
in JSON. For the apt client package, use `sudo apt remove mash-cli`.

## Copies that stay in place

The client uninstall leaves provider histories, unrelated files and retained
service history with their owners. To remove an enrolled machine's stored
chats and memories, retire that machine through the service's administration
workflow. [Remove a machine](shared-index.md#remove-a-machine-or-let-a-rebuilt-one-publish-again)

`mash uninstall --yes` also removes a service that `mash services start` set
up, and keeps its history. The plan's `kept` section says where that history
is and what would delete it.

- **A service without containers** is stopped. Its registration with your
  user's service manager is removed, and so are the downloaded programs in
  `~/.mash/service/native/programs` and an installed Insights runtime with
  its Python and `uv`. Its history, search data, service state and saved
  Insights reports stay in `~/.mash/service/native/data`, and its credentials
  in `~/.mash/service`. Deleting `~/.mash/service` deletes the history for
  good.
- **A service in containers** has its containers and network removed. Its
  history stays in the container runtime's volumes and its credentials in
  `~/.mash/service`.

A later `mash services start` finds the history and credentials again; for a
service without containers it downloads the programs once more. To stop the
service while keeping it installed, run `mash services stop`. To remove only
the Insights runtime, run `mash insights uninstall`.

To remove the containers of any Compose deployment while keeping its history,
run this in `~/.mash/service` or in the directory you installed it in.

```sh
docker compose down
```

Adding `--volumes` deletes its PostgreSQL history, Qdrant data and service
state. Export or back up anything you want to retain before that deletion.
[Back up and restore](backup.md)

<span id="keep-history-for-a-reinstall"></span>

## Prepare for a reinstall

Retained history remains in the Mash service while the client is removed.
Save a private copy of the client configuration and machine credentials
before removing them. The uninstall plan identifies their locations.

Preserve pending-upload state if any sources still await acknowledgment.
`mash status` reports upload state before removal. A replacement client needs
its existing delivery identity or a newly configured service machine.

### Reopen the retained history

1. Reinstall a compatible Mash client.
2. Start the service again with `mash services start`, start your Compose
   deployment, or reconnect to your service.
3. Reuse the saved service connection and token.
4. Run `mash list-chats --limit 5` or open `mash dash`.

Reinstall optional models with `mash models install` for semantic queries.
[Reconnect an agent](agents.md#connect-claude-code-codex-or-copilot) and
[resume indexing](synchronization.md) when ready.
