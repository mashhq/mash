// What the explorer shows: the nodes and links drawn so far, each new
// expansion merged in with new nodes placed beside the node they came from,
// and one node's links grouped as the side panel lists them.
import {
  type Coverage,
  type GraphEdge,
  type GraphNode,
  type Neighbourhood,
  type NodeRef,
  nodeId,
} from "./graph";
import type { Wire } from "./routes";

type Relation = Wire["GraphRelation"];
type More = Neighbourhood["more"][number];
/** How a link reads from the node it starts at, and from the one it ends at. */
const relationWords: Record<Relation, { readonly out: string; readonly in: string }> = {
  in_project: { out: "In project", in: "Chats" },
  chapter_of: { out: "Chapter of", in: "Chapters" },
  choice: { out: "Choices about", in: "Chosen in" },
  references: { out: "Touched", in: "Touched by" },
  in_topic: { out: "Topics", in: "Chats" },
  within: { out: "Within", in: "Narrower topics" },
  cites: { out: "Cites", in: "Cited by" },
  supersedes: { out: "Supersedes", in: "Superseded by" },
  supports: { out: "Supports", in: "Supported by" },
  contradicts: { out: "Contradicts", in: "Contradicted by" },
};

function relationWord(relation: Relation, outward: boolean): string {
  const words = relationWords[relation];
  return outward ? words.out : words.in;
}

/** What is drawn: nodes with their places, links, and what each expansion left out. */
export interface Shown {
  readonly nodes: ReadonlyMap<string, GraphNode>;
  readonly edges: ReadonlyMap<string, GraphEdge>;
  readonly places: ReadonlyMap<string, { readonly x: number; readonly y: number }>;
  /** Nodes the reader expanded, with what their expansion left out. */
  readonly expanded: ReadonlyMap<string, readonly More[]>;
  readonly coverage: readonly Coverage[];
}

export const nothingShown: Shown = {
  nodes: new Map(),
  edges: new Map(),
  places: new Map(),
  expanded: new Map(),
  coverage: [],
};

/** A number in [0, 1) from a text, the same every time. */
export function spread(text: string): number {
  let hash = 2166136261;
  for (let index = 0; index < text.length; index++) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 16777619);
  }
  return (hash >>> 0) / 4294967296;
}

/**
 * An expansion merged into what is shown. Nodes already drawn keep their
 * place and their words (an earlier answer had them); a new node is placed
 * on a ring around the node it came from, at an angle its identity decides,
 * so the same steps always draw the same picture.
 */
export function merge(shown: Shown, around: NodeRef, found: Neighbourhood): Shown {
  const center = nodeId(around);
  const nodes = new Map(shown.nodes);
  const places = new Map(shown.places);
  const focus = found.focus ?? nodes.get(center) ?? placeholder(around);
  nodes.set(center, focus);
  if (!places.has(center)) places.set(center, { x: 0, y: 0 });
  const origin = places.get(center) ?? { x: 0, y: 0 };
  const fresh = found.nodes.filter((item) => !nodes.has(item.id));
  for (const item of found.nodes) if (!nodes.has(item.id)) nodes.set(item.id, item);
  const radius = 1 + Math.sqrt(fresh.length) * 0.6;
  for (const item of fresh) {
    const angle = spread(item.id) * Math.PI * 2;
    const reach = radius * (0.75 + spread(`${item.id}:r`) * 0.5);
    places.set(item.id, {
      x: origin.x + Math.cos(angle) * reach,
      y: origin.y + Math.sin(angle) * reach,
    });
  }
  const edges = new Map(shown.edges);
  for (const edge of found.edges) edges.set(edge.id, edge);
  const expanded = new Map(shown.expanded);
  expanded.set(center, found.more);
  // Coverage is read once per starting point; later expansions keep it.
  const coverage = found.coverage.length ? found.coverage : shown.coverage;
  return { nodes, edges, places, expanded, coverage };
}

function placeholder(identity: NodeRef): GraphNode {
  return {
    id: nodeId(identity),
    ref: identity,
    label: null,
    detail: null,
    level: null,
    chats: null,
    friction: null,
    at: null,
  };
}

/** A node and every link touching it taken away; nodes left with no link go too. */
export function remove(shown: Shown, id: string): Shown {
  const edges = new Map([...shown.edges].filter(([, edge]) => edge.from !== id && edge.to !== id));
  const linked = new Set([...edges.values()].flatMap((edge) => [edge.from, edge.to]));
  const keep = (key: string) => key !== id && (linked.has(key) || shown.expanded.has(key));
  const nodes = new Map([...shown.nodes].filter(([key]) => keep(key)));
  return {
    nodes,
    edges,
    places: new Map([...shown.places].filter(([key]) => nodes.has(key))),
    expanded: new Map([...shown.expanded].filter(([key]) => nodes.has(key))),
    coverage: shown.coverage,
  };
}

/** One node's links as the side panel lists them: by kind of link and direction. */
export interface LinkGroup {
  readonly relation: Relation;
  readonly outward: boolean;
  readonly title: string;
  readonly links: readonly { readonly edge: GraphEdge; readonly other: GraphNode }[];
  /** How many more the service has, beyond those shown. */
  readonly more: number;
}

export function linkGroups(shown: Shown, id: string): LinkGroup[] {
  const groups = new Map<string, LinkGroup & { links: { edge: GraphEdge; other: GraphNode }[] }>();
  for (const edge of shown.edges.values()) {
    const outward = edge.from === id;
    if (!outward && edge.to !== id) continue;
    const other = shown.nodes.get(outward ? edge.to : edge.from);
    if (!other) continue;
    const key = `${edge.relation}:${outward}`;
    const group = groups.get(key) ?? {
      relation: edge.relation,
      outward,
      title: relationWord(edge.relation, outward),
      links: [],
      more: 0,
    };
    group.links.push({ edge, other });
    groups.set(key, group);
  }
  const left = shown.expanded.get(id) ?? [];
  return [...groups.values()]
    .map((group) => ({
      ...group,
      links: group.links.sort(
        (a, b) => (b.other.at ?? 0) - (a.other.at ?? 0) || a.other.id.localeCompare(b.other.id),
      ),
      more: left
        .filter((item) => item.relation === group.relation && item.outward === group.outward)
        .reduce((sum, item) => sum + item.total - item.shown, 0),
    }))
    .sort((a, b) => a.title.localeCompare(b.title));
}
