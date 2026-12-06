# Run the Mash service

Start the Mash service before connecting your histories. The supported local
setup runs Mash, PostgreSQL with TimescaleDB, and Qdrant together with Docker
Compose. It works on a single computer, and the same service can accept
histories from other computers on your private network.

Follow the [Compose setup](../deployment/compose/README.md) to prepare the
server binary, generate credentials and start the three containers.

## Connect this computer

The Compose starter configuration creates the `personal/desktop` machine.
Set `MASH_NODE_TOKEN` in the environment where you run Mash to the token you
generated for Compose. Run `mash init` in a terminal and enter the service
address, group, machine ID and token environment variable when prompted.
Setup finds your histories and lets you review the selection before indexing.

For an existing configuration, choose to review its settings in `mash init`,
or add this connection while keeping your agent selections.

```toml
[server]
api_url = "http://127.0.0.1:8787"
group_id = "personal"
node_id = "desktop"
token_env = "MASH_NODE_TOKEN"
```

Run `mash dash` after setup to browse your history.

Each computer needs its own machine identity and token. Follow
[connect another computer](../deployment/compose/README.md#connect-another-computer)
when the service runs elsewhere.

## Check or restart the service

From `deployment/compose`, check the containers and their logs.

```sh
docker compose ps
docker compose logs mash
docker compose logs postgres
docker compose logs qdrant
```

All three services should be healthy. Check the client connection with
`mash status` or `mash doctor`. The latter reports the cause and repair for
a failed check.

```sh
docker compose restart mash
docker compose up --build --wait
```

The first command restarts Mash with its existing image. Use the second after
replacing the server binary or changing the Compose configuration.

## Where history is stored

PostgreSQL holds chats, messages, turns, tool activity and saved memories.
Qdrant holds the search data built from that history. A third volume keeps
Mash's service state and machine enrollment.

The client retains an upload queue so interrupted ingestion can resume.
Search, reading transcripts and analysis require the configured service.
Your agents retain their original history files.

Compose uses named disk volumes. `docker compose down` stops the stack and
preserves those volumes. Adding `--volumes` deletes the stored history and
service state. Follow the [maintenance instructions](../deployment/compose/README.md#data-and-maintenance)
for backups and upgrades.
