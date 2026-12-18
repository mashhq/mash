# Explore stored dialogue topics

Open **Insights → Themes** to explore the service's stored topic hierarchy.
Choose a period, project, machine or agent, then **Read topics**. Select a topic
to see its children and source-linked supporting chats. Topics describe user
and assistant dialogue; tool calls and outputs are excluded.

**Only this chat** narrows the current selection to that source-qualified
conversation. Press **Read topics** to return to the filter selection.

The same stored assignments supply the hierarchy, topic filters and map.
Changing your selection filters those assignments. It does not discover a
new catalog, change stable topic IDs or run a model. Labels and centroids
are computed from the authorized selected members, so a filtered view does
not borrow words or vectors from excluded conversations.

## Read coverage and freshness

The coverage panel distinguishes selected, processed, classified and
unclassified turns. A turn can remain unclassified. Missing or stale
hierarchies are labelled honestly; opening this page never rebuilds them.

The service maintains topics after canonical history changes. It needs its
local installed embedding model for new assignments. Install models explicitly
with `mash models install` on the computer running the service. Reads need
neither an API key nor the optional numerical Insights runtime. A remote-only
embedding configuration does not enable automatic topic maintenance.

From and Through use the home time zone shown on the page. The default is
the last 30 days, from midnight on the first day through midnight after
the last. Undated messages are outside a dated selection.

Reads have bounded evidence and response sizes. Narrow the period or select
fewer chats if the service refuses a selection. The complete-group maintenance
limit is 20,000 dialogue turns and 64 MiB of prepared dialogue; the service
does not publish a prefix as complete. A group near that limit has little
growth headroom, even when individual filtered reads are small.

When history changes, the dashboard clears its current topic evidence and
map. Press **Read topics** again to read the new selection.

## Map

The map positions base topics using their selected centroids. Select a map
label to open the same topic and supporting chats as the list. Distances are
a display approximation, not a measure of topic membership or quality.

Layout runs in a browser worker using pinned UMAP code and a fixed seed.
The same sorted inputs reproduce a layout; changed inputs may move points.
Superseded workers are terminated. A failed, slow or oversized layout leaves
the hierarchy list usable. Map input is capped at 2,000 topics and two million
vector values; layout has a 15-second deadline. Nothing is sent to another
service for layout.

## Follow a project's phases

Open **Insights → Project timeline** to follow the same stored topics over
time. Select a topic to see its dialogue turns by day and supporting chats.
Each selected turn is counted once, at its first selected dialogue message.
Undated turns are omitted from this table. This view does not fit separate
phases or change the hierarchy.

## Categories and historical analyses

**Use my categories** opens the separate supplied-category analysis. Describe
the categories you care about and review their similarity thresholds. A chat
may match several categories; others remain unclassified. This explicit
analysis uses the numerical Insights runtime and installed embeddings.
It does not replace the service's topic hierarchy.

**Historical saved analyses** reads existing definitions and results with
their original methods and labels. NMF, LDA, BERTopic and ad hoc cluster
fitting requests are retired on the service. They are refused explicitly,
never interpreted as requests for stored topics.

A historical result that is absent or invalidated cannot be recreated with
a retired method. Its original definition is preserved. Open Themes for a
new stored-topic view instead. Forgetting history invalidates affected saved
results and removes their evidence.

Agents can read the stored hierarchy through `analyze_history` with
`request.action = "stored_topics"` and an optional `request.selection`.
Selection dates use epoch milliseconds, with an inclusive start and
exclusive end. Source-qualified chat references preserve machine identity.
This request reads the same authenticated service endpoint as the dashboard.
