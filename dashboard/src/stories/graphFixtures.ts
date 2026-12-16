// The demo's made-up graph for stories, read through the explorer's own
// parser and laid out as the explorer lays it out.
import { type NodeRef, nodeId, parseNeighbourhood, quietKinds } from "../lib/graph";
import { settle } from "../lib/graphLayout";
import { merge, nothingShown, type Shown } from "../lib/graphShown";
import { demoAnswer } from "./fixtures";

/** The demo's graph around one node, expanded from there through `then`, laid out as the explorer lays it out. */
export function graphFixture(
  focus: NodeRef,
  then: readonly NodeRef[] = [],
  kinds = quietKinds,
): Shown {
  const query = (at: NodeRef) =>
    `?${new URLSearchParams({ kind: at.kind, scope: at.scope, key: at.key, limit: "12", kinds: kinds.join(",") })}`;
  let shown = nothingShown;
  for (const at of [focus, ...then]) {
    const merged = merge(
      shown,
      at,
      parseNeighbourhood(demoAnswer("/api/graph/neighbourhood", query(at))),
    );
    const before = shown;
    const moving = new Set([...merged.nodes.keys()].filter((id) => !before.nodes.has(id)));
    if (before === nothingShown) moving.delete(nodeId(at));
    shown = settle(merged, moving);
  }
  return shown;
}
