# Graph explorer

The dashboard's graph explorer (`#/graph`) draws the links Mash already
stores between projects, chats, chapters, topics, choice subjects, pull
requests, issues, commits, files and memories. It starts from one node and
grows one hop at a time. There is no separate entity store and no new
extraction: every edge is a reading of rows the service already keeps (#374).

## Design study

What the established tools do, and what Mash takes from each:

- **Search first, then expand one hop.** Neo4j Bloom calls itself
  search-first: a search bar suggests matches, and expanding a node shows its
  immediate neighbours, optionally by one relationship type, capped by a
  node query limit ([search bar](https://neo4j.com/docs/bloom-user-guide/current/bloom-visual-tour/search-bar/),
  [scene interactions](https://neo4j.com/docs/bloom-user-guide/current/bloom-visual-tour/bloom-scene-interactions/)).
  Kumu's focus mode grows and shrinks by degree from one or more roots, and
  its prompted mode starts from a search box rather than the whole map
  ([focus](https://docs.kumu.io/guides/focus.md)). Gephi's equivalent is the
  ego-network filter, a node and a depth
  ([example](https://markhneedham.com/blog/2012/04/30/gephi-centring-a-graph-around-an-individual-node/)).
  Mash: the page opens on a search box (or on the node a page sent it from);
  selecting a node and pressing Expand adds its neighbours, each kind of link
  capped, with the count left over shown. The whole graph is never fetched.
- **Open from the item you are reading.** Obsidian's local graph shows the
  notes linked to the active note, each depth adding the next ring, with
  filters and colour groups ([graph view](https://obsidian.md/help/Plugins/Graph+view)).
  Mash: chats, memories, references and projects have an "Explore links"
  action that opens the explorer centred on them.
- **Choose which kinds of link show.** Bloom perspectives hide relationship
  types ([perspectives](https://neo4j.com/docs/bloom-user-guide/current/bloom-perspectives/perspective-creation/)).
  Mash: filters by node kind, plus the page's period, project and agent scope.
  Chapters are off by default, since a chat already stands for them.
- **Readable at any size: semantic zoom and focus + context.** Sigma 3 draws
  a label only for nodes at least `labelRenderedSizeThreshold` pixels wide and
  at most about `labelDensity` labels per `labelGridCellSize` cell, largest
  first, so zooming in reveals more
  ([settings](https://github.com/jacomyal/sigma.js/blob/sigma%403.0.3/packages/sigma/src/settings.ts),
  [labels](https://github.com/jacomyal/sigma.js/blob/sigma%403.0.3/packages/sigma/src/core/labels.ts)).
  Its use-reducers example dims everything outside the hovered node's
  neighbourhood ([use-reducers](https://github.com/jacomyal/sigma.js/blob/sigma%403.0.3/packages/storybook/stories/1-core-features/4-use-reducers/index.ts)).
  Mash: the selected node and its neighbours stay bright and labelled, the rest
  dims; node size grows with the chats under a node. Hover does not fire on
  touch, so a tap selects ([touch captor](https://github.com/jacomyal/sigma.js/blob/sigma%403.0.3/packages/sigma/src/core/captors/touch.ts)).
- **Colour by category.** The cluster example colours by community
  ([cluster-label](https://github.com/jacomyal/sigma.js/blob/sigma%403.0.3/packages/storybook/stories/2-advanced-usecases/cluster-label/index.ts)).
  Mash colours by node kind, from the theme's chart roles; a one-hop
  neighbourhood is small enough that Louvain communities add nothing, and edge
  bundling (which Sigma 3 does not do) is not needed at these sizes.
- **Stable layout.** ForceAtlas2 run synchronously for a fixed number of
  iterations is deterministic given starting positions, and fails when every
  node starts at the origin ([layout-forceatlas2](https://graphology.github.io/standard-library/layout-forceatlas2.html)).
  Mash places a new node near the node it was expanded from, at an angle
  derived from its key, keeps existing nodes where they are, then runs a fixed
  number of iterations with `inferSettings`. The same graph always draws the
  same way, which the visual baselines rely on.
- **Not only a canvas.** Accessible graph guidance pairs the drawing with a
  description and keyboard traversal, and a table of each node's edges
  ([Neo4j](https://neo4j.com/blog/graph-database/how-to-make-graphs-accessible/),
  [MermaidAccess](https://samkacer.github.io/MermaidAccessDemo/guide)).
  Mash: the side panel lists the selected node's links grouped by kind, each a
  button that selects that node, with its evidence and page links; on a phone
  the panel sits under the drawing.

## Storage and service

Storage was decided before the study: no graph database and no PostgreSQL
extension (Apache AGE is out: extensions are forbidden, and it has no build
for the PostgreSQL Mash runs). The graph is two logical analytics views,
`graph_edges` and `graph_nodes` (`crates/mash-sync/src/history/analytics/scope.sql`),
defined over the scoped views agents already read: chats, references,
chapter_notes, annotation_facts, topic_phrases, topics, subject_mentions,
subjects, evidence, memory_records and memory_links. They are not tables:
there is nothing to keep in step, and `forget`, tombstones, the group and
machine scope, and the selection's period, projects and agents apply exactly as
they do to those views. Agents read them with SQL like any other view.

A node is `(kind, scope, key)`: the machine for chats, chapters and memories,
the repository for commits and files, and empty for the rest. Edges carry the
chat and message they rest on, where there is one: a reference's message, a
choice's or topic phrase's cited message, a chapter's first message, a
memory's cited message. Links between topics and between memories have none.

Friction moments name no subject, so they are not edges: a chat's and a
chapter's friction count is part of the node.

`POST /v1/graph/neighbourhood` (protocol 5) answers one node's links through
the analytics reader (`mash_analytics_reader`, read-only, bounded time, rows
and bytes): at most `limit` neighbours per kind of link and direction (12 by
default, 50 at most), the totals beyond that, the coverage of the derived
fields its links come from, and labels. `POST /v1/graph/find` answers nodes
whose label contains a text. Both are reads. The dashboard relays them as
`/api/graph/neighbourhood` and `/api/graph/find`, masking labels and details
under the machine's output policy; agents read them through the
`explore_links` MCP tool. Whole-graph algorithms, if they are ever needed,
would run in the Insights runtime over an edge list read from `graph_edges`.
Revisit if PostgreSQL ships SQL/PGQ property graph queries.

## Front end

Sigma 3 draws a Graphology graph on WebGL; `graphology-layout-forceatlas2`
places it. Both are established (Sciences Po médialab's OuestWare/Sigma and
Graphology) and small beside a hand-written WebGL renderer. Colours come from
the theme's chart roles read at runtime, so no literal colour enters the code.
The building blocks (`GraphCanvas`, `GraphPanel`) have stories with made-up
data, and `e2e/graph.spec.ts` drives the page against the demo backend.
