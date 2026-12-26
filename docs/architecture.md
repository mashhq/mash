# How Ragabond works

Ragabond reads the history you choose from [supported agents](supported-agents.md)
and sends it to your authenticated Ragabond service. The agents keep their original
chats. You can run the service on the same computer or on another computer
you control.

## One history service

The service stores canonical chats, messages, turns, tool activity and memories
in PostgreSQL. It builds its Qdrant search index from that history. The
[dashboard](dashboard.md), [terminal commands](search.md) and
[agents connected through MCP](mcp.md) all read the same service.

On each computer, Ragabond's history adapters read the selected agent files.
A persistent upload queue keeps unfinished ingestion available for retry.
The service commits accepted history before updating search views, and reports
when those views need to catch up.

Search covers user and assistant dialogue. Tool calls and their outputs remain
available when reading or exporting a chat. Word search works without models.
Optional embeddings add [search by meaning](indexing.md#enable-semantic-search).

## Connect your computers

Each computer uses a machine identity and bearer token. Machines in the same
configured group can search their combined histories. The dashboard can show
every connected machine or one selected machine.

The Ragabond service is PostgreSQL, Qdrant and the Ragabond server together. On the
computer you work at, `mash services start` runs them
[without containers or in Docker or Podman](local-search.md); on a server for
several computers, the [Docker Compose setup](../deployment/compose/README.md)
runs them. Only the authenticated Ragabond HTTP service is exposed to clients. Search, transcripts and analytical queries require that service
to be reachable.

Read [how to connect machines](shared-index.md) and
[how Ragabond handles your history](privacy.md) before uploading sensitive chats.

## Analyze stored history

Insights queries versioned logical views of the PostgreSQL history.
The server applies machine authorization and masking before returning data.
The dashboard, CLI and agent tools use the same analytical contract, including
source identities, revisions and coverage. Saved reports are tied to the
history they analyzed.
