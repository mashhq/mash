// Where the explorer's nodes sit. ForceAtlas2, run for a fixed number of
// iterations from places the model chose, is deterministic: the same steps
// draw the same picture. Nodes already shown are fixed, so an expansion only
// arranges what it added around them.
import Graph from "graphology";
import forceAtlas2 from "graphology-layout-forceatlas2";
import type { Shown } from "./graphShown";

const ITERATIONS = 120;

/** What is shown, with the nodes in `moving` arranged and the rest left where they were. */
export function settle(shown: Shown, moving: ReadonlySet<string>): Shown {
  if (moving.size === 0) return shown;
  const graph = new Graph({ multi: true });
  for (const [id] of shown.nodes) {
    const at = shown.places.get(id) ?? { x: 0, y: 0 };
    graph.addNode(id, { x: at.x, y: at.y, size: 1, fixed: !moving.has(id) });
  }
  for (const edge of shown.edges.values())
    if (graph.hasNode(edge.from) && graph.hasNode(edge.to))
      graph.addEdgeWithKey(edge.id, edge.from, edge.to);
  forceAtlas2.assign(graph, {
    iterations: ITERATIONS,
    settings: { ...forceAtlas2.inferSettings(graph), adjustSizes: false },
  });
  const places = new Map(shown.places);
  graph.forEachNode((id, attributes) => {
    places.set(id, { x: attributes.x as number, y: attributes.y as number });
  });
  return { ...shown, places };
}
