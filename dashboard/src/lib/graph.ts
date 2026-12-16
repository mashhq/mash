// The graph explorer: the links Mash already stores between projects, chats,
// chapters, topics, choice subjects, references and memories, read one node
// at a time from the service and grown by the reader one hop at a time. The
// whole graph is never fetched. This module holds the model: reading,
// merging an expansion into what is shown, placing new nodes beside the
// node they came from, and each node's words and page.
import { read } from "./api";
import type { Shown } from "./graphShown";
import { type ReferenceKind, referenceTitle, shortName } from "./references";
import { chatHref, projectHref, recordHref, referenceHref, searchHref } from "./route.svelte";
import type { Answer, Wire } from "./routes";

export type NodeKind = Wire["GraphNodeKind"];

export type Coverage = Wire["FieldCoverage"];
type Relation = Wire["GraphRelation"];

/** A node's identity: scope is the machine for chats, chapters and memories,
 * the repository for commits and files, and empty for the rest. */
export interface NodeRef {
  readonly kind: NodeKind;
  readonly scope: string;
  readonly key: string;
}

export interface GraphNode {
  /** `nodeId` of its identity: the key it is drawn and selected under. */
  readonly id: string;
  readonly ref: NodeRef;
  readonly label: string | null;
  readonly detail: string | null;
  readonly level: number | null;
  readonly chats: number | null;
  readonly friction: number | null;
  readonly at: number | null;
}

interface Evidence {
  readonly node: string;
  readonly chatId: string;
  readonly messageId: string | null;
}

export interface GraphEdge {
  readonly id: string;
  readonly relation: Relation;
  readonly from: string;
  readonly to: string;
  readonly detail: string | null;
  readonly evidence: Evidence | null;
}

/** Links of one kind and direction the service left out of an expansion. */
interface More {
  readonly relation: Relation;
  readonly kind: NodeKind;
  readonly outward: boolean;
  readonly shown: number;
  readonly total: number;
}

export interface Neighbourhood {
  readonly focus: GraphNode | null;
  readonly nodes: readonly GraphNode[];
  readonly edges: readonly GraphEdge[];
  readonly more: readonly More[];
  readonly coverage: readonly Coverage[];
}

export const nodeKinds: readonly NodeKind[] = [
  "project",
  "chat",
  "chapter",
  "topic",
  "subject",
  "pull_request",
  "issue",
  "commit",
  "file",
  "memory",
];

/** Kinds shown until the reader asks for more: a chat stands for its chapters. */
export const quietKinds: readonly NodeKind[] = nodeKinds.filter((kind) => kind !== "chapter");

export const kindNames: Record<NodeKind, { readonly one: string; readonly many: string }> = {
  project: { one: "Project", many: "Projects" },
  chat: { one: "Chat", many: "Chats" },
  chapter: { one: "Chapter", many: "Chapters" },
  topic: { one: "Topic", many: "Topics" },
  subject: { one: "Subject", many: "Subjects" },
  pull_request: { one: "Pull request", many: "Pull requests" },
  issue: { one: "Issue", many: "Issues" },
  commit: { one: "Commit", many: "Commits" },
  file: { one: "File", many: "Files" },
  memory: { one: "Memory", many: "Memories" },
};

/** The theme's chart role each kind is drawn in; related kinds share one. */
export const kindRole: Record<NodeKind, string> = {
  project: "--chart-1",
  chat: "--chart-2",
  chapter: "--chart-7",
  topic: "--chart-3",
  subject: "--chart-4",
  pull_request: "--chart-5",
  issue: "--chart-5",
  commit: "--chart-8",
  file: "--chart-8",
  memory: "--chart-6",
};

export function nodeId(ref: NodeRef): string {
  return JSON.stringify([ref.kind, ref.scope, ref.key]);
}

function evidence(row: Wire["GraphEvidence"] | null | undefined): Evidence | null {
  return row ? { node: row.node, chatId: row.chat_id, messageId: row.message_id ?? null } : null;
}

function ref(row: { kind: NodeKind; scope?: string; key: string }): NodeRef {
  return { kind: row.kind, scope: row.scope ?? "", key: row.key };
}

function node(row: Wire["GraphNode"]): GraphNode {
  const identity = ref(row);
  return {
    id: nodeId(identity),
    ref: identity,
    label: row.label ?? null,
    detail: row.detail ?? null,
    level: row.level ?? null,
    chats: row.chats ?? null,
    friction: row.friction ?? null,
    at: row.at ?? null,
  };
}

export function parseNeighbourhood(body: Answer<"/api/graph/neighbourhood">): Neighbourhood {
  return {
    focus: body.focus ? node(body.focus) : null,
    nodes: body.nodes.map(node),
    edges: body.edges.map((row) => {
      const from = nodeId(ref(row.from));
      const to = nodeId(ref(row.to));
      return {
        id: JSON.stringify([row.relation, from, to]),
        relation: row.relation,
        from,
        to,
        detail: row.detail ?? null,
        evidence: evidence(row.evidence),
      };
    }),
    more: body.more.map((row) => ({ ...row })),
    coverage: body.coverage,
  };
}

/** The chats links are read from, and the kinds of node shown. */
export interface Filters {
  /** Days back from now, or 0 for all time. */
  readonly days: number;
  readonly project: string;
  readonly agent: string;
  readonly machine: string;
  readonly kinds: readonly NodeKind[];
}

export const noFilters: Filters = {
  days: 0,
  project: "",
  agent: "",
  machine: "",
  kinds: quietKinds,
};

function filterParams(filters: Filters, now: number): Record<string, string> {
  const params: Record<string, string> = {};
  if (filters.days > 0) params.start = String(now - filters.days * 86_400_000);
  if (filters.project) params.project = filters.project;
  if (filters.agent) params.agent = filters.agent;
  if (filters.machine) params.machine = filters.machine;
  if (filters.kinds.length < nodeKinds.length) params.kinds = filters.kinds.join(",");
  return params;
}

export async function neighbourhood(
  focus: NodeRef,
  filters: Filters,
  limit: number,
  signal: AbortSignal,
  /** Also count the chats annotation covers: asked once per starting point. */
  coverage = false,
  now = Date.now(),
): Promise<Neighbourhood> {
  const params = new URLSearchParams({
    kind: focus.kind,
    scope: focus.scope,
    key: focus.key,
    limit: String(limit),
    ...filterParams(filters, now),
    ...(coverage ? { coverage: "true" } : {}),
  });
  return parseNeighbourhood(await read("/api/graph/neighbourhood", params, signal, 45_000));
}

export async function find(
  text: string,
  filters: Filters,
  signal: AbortSignal,
  now = Date.now(),
): Promise<GraphNode[]> {
  const params = new URLSearchParams({ text, limit: "12", ...filterParams(filters, now) });
  const body = await read("/api/graph/find", params, signal, 45_000);
  return body.nodes.map(node);
}

function clip(text: string, length: number): string {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > length ? `${line.slice(0, length - 1)}…` : line;
}

/** What a node is called where it is drawn and listed. */
export function nodeTitle(item: GraphNode, length = 64): string {
  const { kind, key } = item.ref;
  switch (kind) {
    case "pull_request":
    case "issue":
    case "commit":
    case "file":
      return kind === "file" ? (key.split("/").pop() ?? key) : shortName(kind, key);
    default:
      return item.label
        ? clip(item.label, length)
        : `Untitled ${kindNames[kind].one.toLowerCase()}`;
  }
}

/** The line under a node's title in the side panel. */
export function nodeLine(item: GraphNode): string {
  const parts: string[] = [kindNames[item.ref.kind].one];
  const { kind, key } = item.ref;
  if (kind === "pull_request" || kind === "issue" || kind === "commit" || kind === "file")
    parts[0] = referenceTitle(kind as ReferenceKind, key);
  if (kind === "topic" && item.level !== null)
    parts.push(item.level === 0 ? "base topic" : `level ${item.level}`);
  if (item.chats !== null)
    parts.push(`${item.chats.toLocaleString()} ${item.chats === 1 ? "chat" : "chats"}`);
  if (item.friction)
    parts.push(`${item.friction} friction ${item.friction === 1 ? "moment" : "moments"}`);
  return parts.join(" · ");
}

/** The page a node opens, where it has one. A chapter opens its chat at its first message. */
export function nodeHref(item: GraphNode, shown?: Shown): string | null {
  const { kind, scope, key } = item.ref;
  switch (kind) {
    case "chat":
      return chatHref(key, scope);
    case "chapter": {
      const chapter = [...(shown?.edges.values() ?? [])].find(
        (edge) => edge.relation === "chapter_of" && edge.from === item.id,
      );
      return chapter?.evidence ? chatHref(chapter.evidence.chatId, scope, key) : null;
    }
    case "project":
      return projectHref(key);
    case "memory":
      return recordHref(key, scope);
    case "pull_request":
    case "issue":
    case "commit":
    case "file":
      return referenceHref(kind, key, kind === "file" ? scope : "");
    case "topic":
    case "subject":
      return item.label ? searchHref({ q: item.label }) : null;
  }
}

export function evidenceHref(edge: GraphEdge): string | null {
  const at = edge.evidence;
  return at ? chatHref(at.chatId, at.node, at.messageId ?? "") : null;
}

/** The explorer's own address, centred on a node. */
export function graphHref(focus?: NodeRef): string {
  if (!focus) return "#/graph";
  // `scope=` is the dashboard's machine choice on every page, so the node's
  // scope travels as `in`.
  return `#/graph?${new URLSearchParams({ kind: focus.kind, in: focus.scope, key: focus.key })}`;
}

/** The node an address centres on, if it names one. */
export function focusOf(params: string): NodeRef | null {
  const query = new URLSearchParams(params);
  const kind = query.get("kind");
  const key = query.get("key");
  if (!kind || !key || !nodeKinds.includes(kind as NodeKind)) return null;
  return { kind: kind as NodeKind, scope: query.get("in") ?? "", key };
}

/** "Topics and choices cover 40 of 120 chats": said only when links are missing. */
export function coverageNote(coverage: readonly Coverage[]): string | null {
  const notes = coverage.find((item) => item.field === "chapter_notes");
  const topics = coverage.find((item) => item.field === "topic_hierarchy");
  const read = notes ?? topics;
  if (!read || read.chats === 0) return null;
  const covered = (read.current ?? 0) + (read.stale ?? 0);
  if (covered >= read.chats) return null;
  return `Topics, chapters and choices cover ${covered.toLocaleString()} of ${read.chats.toLocaleString()} chats: the rest are not annotated yet.`;
}
