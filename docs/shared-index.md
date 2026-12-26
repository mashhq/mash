# Connect machines to one Ragabond service

Use the same Ragabond service for your laptop, workstation and other computers.
Each machine has its own identity and credential. Machines in one group can
search and read the group's retained history.

| What you want to do | Where to start |
| --- | --- |
| Search connected machines | [Search across your machines](search-across-machines.md) |
| Connect another computer | [Connect and review this computer](#join-and-review-each-computer) |
| Run a server | [Start the Compose stack](#1-set-up-the-server) |
| Read chats from your phone | [Open the dashboard remotely](dashboard-access.md) |

## Before sharing

Indexing uploads the histories you select, including retained attachments,
to your server. Anyone with a valid machine token for the group can read
that history. Review your provider selections, history range and credential
masking before the first index. [History and privacy](privacy.md)

## What runs where

| Where | What runs |
| --- | --- |
| The service host | Ragabond, PostgreSQL and Qdrant with persistent storage |
| Each computer with agent histories | The Ragabond ingestion client and its durable pending-upload queue |
| A computer used only to search | Ragabond CLI, MCP, dashboard or desktop connected to the service |

PostgreSQL owns retained chats, messages, memories and source revisions.
Qdrant holds the search data derived from those records. The service commits
accepted history before refreshing search. Use the same Ragabond release for
the service and clients. [How Ragabond works](architecture.md)

<span id="the-quick-way"></span>

## 1. Set up the server

Follow the [Docker Compose setup](../deployment/compose/README.md).
It starts all three services, creates separate database credentials for
writes and analytical reads, and exposes Ragabond on loopback by default.

To connect other computers, bind Ragabond's published port to the host's private
network address or put an HTTPS reverse proxy on your private network in front
of it. Keep PostgreSQL and Qdrant on the Compose internal network.

<span id="set-up-with-tailscale"></span>

### Use Tailscale

Connect the host and clients to your tailnet. Set `MASH_BIND_ADDRESS` in the
Compose `.env` to the host's Tailscale address, then run
`docker compose up --build --wait`. Use that address and port in client
connections. You can also configure Tailscale Serve to proxy Ragabond's loopback
port and use its HTTPS address.

Set up [a dashboard with an admin key](#manage-machines-from-any-computer)
before approving connections.

## 2. Connect each computer

Install the Ragabond client on each computer. The service already owns its
PostgreSQL and Qdrant dependencies. Choose which histories this computer
will upload before running its first index.

<span id="join-and-review-each-computer"></span>

### From Setup

1. On the computer you're connecting, open Ragabond Setup and expand **Connect to
   an existing server**. Enter the server address and a unique machine name.
2. In the server's dashboard, open **Machines → Connection requests**.
   Compare the machine name and code with the new computer's screen, choose
   a group if asked, then approve. The request expires after 10 minutes.
3. Keep Setup open while Ragabond saves the connection. Review the history range
   and which agents to index before starting the first upload.

Ragabond saves the service address, group and machine identity, and keeps the
credential in the private `~/.mash/node.env` file.

### Scripted setup

Existing scripts can still use `mash init --join`. From `deployment/compose`,
register a unique machine name and print its one-time credential.

```sh
docker compose stop mash
docker compose run --rm --no-deps mash \
  --add-node personal/laptop --api-url http://YOUR_PRIVATE_ADDRESS:8787
docker compose up --wait mash
```

Keep the printed `join` value private. Run this on the machine you're connecting.

```sh
mash init --join 'JOIN_STRING_FROM_SERVER' --no-index --no-agents
```

Review provider selections and the history range in
[configuration](configuration.md), then run `mash init` to connect agents
and index when ready.

### By hand

For a machine listed in the service's `server.toml`, keep its existing
provider selections and add the connection below to the client's configuration.

```toml
[index]
since_days = 90

[server]
api_url = "http://YOUR_PRIVATE_ADDRESS:8787"
group_id = "personal"
node_id = "laptop"
token_env = "MASH_NODE_TOKEN"
```

Set `MASH_NODE_TOKEN` to that machine's token wherever Ragabond runs, including
the shell, agent MCP processes and watcher. The group and node must match
the service registration. Keep credentials out of Git.

## 3. Publish and check

Run these commands on each computer with histories to upload.

```sh
mash index
mash status
```

Check for pending uploads, rejected sources and incomplete search data.
After fixing a connection failure, rerun `mash index` to resume its durable
queue. Successfully accepted sources remain in PostgreSQL. A malformed
refresh preserves the last accepted version of that source.

Use a [watcher](synchronization.md) on each computer for ongoing updates.
The history range controls which native sources a pass reads. Previously
retained chats remain available until removed through a supported history
operation.

## Search

[Search across your machines](search-across-machines.md) explains machine
filters and how to open a message from another computer.

## Manage machines from any computer

The dashboard's **Machines** page shows the service connection and registered
machines. To enable administration, create an admin key on the service host.

```sh
docker compose stop mash
docker compose run --rm --no-deps mash --add-admin laptop
docker compose up --wait mash
```

The key is printed once. Use a computer already connected to this server.
For a first Compose installation, the
[configured machine](../deployment/compose/README.md#start-a-source-build)
can be the managing computer. In **Machines**, choose **Manage this server**
and save the key after verification. Ragabond keeps it in the private
`~/.mash/admin.env` file. A remotely accessible dashboard requires its normal
sign-in and service-management configuration before using privileged controls.

Run `--add-admin` with the same name to replace a key, or `--revoke-admin NAME`
to revoke it. Use the same stopped-service Compose command pattern.

## Remove a machine, or let a rebuilt one publish again

A machine's durable upload state identifies its ingestion sequence. Preserve
that state across client upgrades. For a replacement client whose state was
lost, create a new machine identity or retire the previous history before
starting again. [Back up retained history](backup.md) first when you need it.

For an enrolled machine, **Remove** in Machines revokes its credential and
retains history. **Delete what it published** removes retained history after
you confirm the machine name.

For a statically configured machine, use the service maintenance command.

```sh
docker compose stop mash
docker compose run --rm --no-deps mash --retire-node personal/laptop
docker compose up --wait mash
```

Retirement permanently deletes that machine's retained chats, memories,
attachments and search data. The agent's original files stay on its computer.
If the machine is leaving permanently, also remove its static registration
and environment token from Compose before restarting.

### Revoke or replace a computer's credential

Use **Remove** in Machines to revoke an enrolled machine's credential. To
reconnect a machine whose credential was revoked, start a connection
request from that machine. Compare its code in **Connection requests** and
choose **Approve and replace credential**.
For a static registration, change or remove its `[[nodes]]` entry in
`server.toml` and the corresponding Compose environment token, then restart
Ragabond. Revoking a credential retains history until it is explicitly retired.

Read the [upgrade guide](upgrades.md#upgrade-a-shared-index) before replacing
service binaries or database versions.
