# Run the Mash service

Start the Mash service before connecting your histories. It runs Mash,
PostgreSQL with TimescaleDB, Qdrant and the Insights runtime as containers,
so the computer needs [Docker](https://docs.docker.com/get-started/get-docker/)
or Podman with Compose.

```sh
mash services start
```

```text
The Mash service 0.4.0 is running at http://127.0.0.1:8787.
This computer is personal/desktop; its token is saved for Mash as MASH_NODE_TOKEN.
Settings and credentials: /home/you/.mash/service
Next: mash init
```

The first run writes the service's Compose files and freshly generated
credentials to `~/.mash/service`, downloads about 4 GiB of images and waits
until every container is healthy. The service answers on this computer only.
`mash init` and `mash dash` then connect to it without asking for an address
or a token. `mash services start` is in releases after 0.4.0-rc.1.

Run `mash services start` again whenever the service is stopped, and after upgrading
Mash: it moves the service to the release of the `mash` you run and keeps its
credentials and history. `mash services stop` stops the containers and keeps
everything else. Mash prefers Docker and uses Podman when Docker is not
running. With Podman, install a Compose provider as well, such as the
`docker-compose` plugin or `podman-compose`.

## Change the port

The first start uses port 8787, or the next free port after it when another
program has that one, and says which. To move the service later, set
`MASH_PORT` in `~/.mash/service/.env` and run `mash services start` again.
Then rerun `mash init` and review the service connection so this computer
uses the new address.

## Import a very large history

PostgreSQL and the Mash server may each use 2 GiB of memory. Importing a
history of around a million messages needs more: set `MASH_POSTGRES_MEMORY=6g`
and `MASH_SERVER_MEMORY=4g` in `~/.mash/service/.env`, run
`mash services start`, then import. The service allows one import
30 minutes; a history of that size took 22 minutes on a fast disk.

<span id="connect-this-computer"></span>

## Use a service on another computer

The same service can accept histories from several computers on your private
network. Run it on the computer or server that stays on with the
[Compose setup](../deployment/compose/README.md), then give each other
computer its own machine identity and token.
[Connect another computer](../deployment/compose/README.md#connect-another-computer)

On a computer that uses a service running elsewhere, skip `mash services start`. Set
the token's environment variable, run `mash init`, choose to connect to a
service running elsewhere, and enter its address, group, machine ID and the
variable's name. The result is this section of the configuration:

```toml
[server]
api_url = "https://mash.example.internal:8787"
group_id = "personal"
node_id = "laptop"
token_env = "MASH_NODE_TOKEN"
```

## Check or restart the service

Check the client connection with `mash status` or `mash doctor`. The latter
reports the cause and repair for a failed check. `mash services start` brings a
stopped service back and waits until it is healthy.

For the containers and their logs, run Compose in `~/.mash/service`, or in
the directory you installed the Compose setup in.

```sh
cd ~/.mash/service
docker compose ps
docker compose logs mash
docker compose logs postgres
docker compose logs qdrant
```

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
