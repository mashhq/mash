import { describe, expect, it } from "vitest";
import { type Neighbourhood, type NodeRef, nodeId } from "./graph";
import { settle } from "./graphLayout";
import { merge, nothingShown } from "./graphShown";

const focus: NodeRef = { kind: "subject", scope: "", key: "s1" };
function answer(count: number): Neighbourhood {
  const nodes = Array.from({ length: count }, (_, index) => {
    const ref: NodeRef = { kind: "chat", scope: "laptop", key: `c${index}` };
    return {
      id: nodeId(ref),
      ref,
      label: `Chat ${index}`,
      detail: null,
      level: null,
      chats: null,
      friction: null,
      at: index,
    };
  });
  return {
    focus: null,
    nodes,
    edges: nodes.map((item) => ({
      id: `choice:${item.id}`,
      relation: "choice" as const,
      from: item.id,
      to: nodeId(focus),
      detail: null,
      evidence: null,
    })),
    more: [],
    coverage: [],
  };
}

describe("settle", () => {
  it("draws the same steps the same way and keeps nodes already shown in place", () => {
    const first = merge(nothingShown, focus, answer(6));
    const moving = new Set(first.nodes.keys());
    const once = settle(first, moving);
    const twice = settle(first, moving);
    expect([...once.places]).toEqual([...twice.places]);
    const center = once.places.get(nodeId(focus));
    const grown = merge(once, { kind: "chat", scope: "laptop", key: "c0" }, answer(3));
    const added = new Set([...grown.nodes.keys()].filter((id) => !once.nodes.has(id)));
    const after = settle(grown, added);
    expect(after.places.get(nodeId(focus))).toEqual(center);
  });

  it("leaves a picture with nothing new alone", () => {
    const first = merge(nothingShown, focus, answer(2));
    expect(settle(first, new Set())).toBe(first);
  });
});
