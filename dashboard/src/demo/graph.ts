// The demo's graph: the links the service would read from the demo's made-up
// history. Chats, their projects, references and memories come from the
// demo itself; topics, choice subjects and chapters, which a model would
// have written, are made up here in the same world. Answered with the
// service's own rules: links touching one node, capped per kind of link and
// direction, latest first, with what was left out.
import type { Answer, Wire } from "../lib/routes";
import { chats } from "./history";
import { chatProject } from "./projects";
import { records } from "./records";
import { demoReferences } from "./references";
import type { DemoChat } from "./writing";

type Node = Wire["GraphNode"];
type Edge = Wire["GraphEdge"];
type Ref = Wire["GraphNodeRef"];
type Kind = Wire["GraphNodeKind"];

const DAY = 86_400_000;

/** Every demo chat covered: the made-up topics and choices stand for all of them. */
const covered = (field: string): Wire["FieldCoverage"] => ({
  field,
  chats: chats.length,
  current: chats.length,
  stale: 0,
  missing: 0,
  excluded: 0,
  failed: 0,
});

/** Base topics under their parents, and the chats whose phrases fall under each. */
const topics: readonly {
  readonly id: string;
  readonly title: string;
  readonly parent?: string;
  readonly chats?: readonly string[];
}[] = [
  { id: "t-accounts", title: "Accounts and sign-in" },
  { id: "t-money", title: "Payments and billing" },
  { id: "t-reliability", title: "Reliability and speed" },
  {
    id: "t-tokens",
    title: "Session tokens",
    parent: "t-accounts",
    chats: ["sign-in-tokens", "mobile-keychain-follow-up", "service-authentication"],
  },
  {
    id: "t-keys",
    title: "Keys and secrets",
    parent: "t-accounts",
    chats: ["rotate-deploy-keys", "service-authentication"],
  },
  {
    id: "t-exports",
    title: "Invoice exports",
    parent: "t-money",
    chats: ["invoice-export-queue", "rename-billing-tables"],
  },
  { id: "t-refunds", title: "Refunds and rounding", parent: "t-money", chats: ["refund-rounding"] },
  {
    id: "t-tests",
    title: "Flaky tests and outages",
    parent: "t-reliability",
    chats: ["flaky-checkout-test", "checkout-outage-review"],
  },
  {
    id: "t-speed",
    title: "Page and upload speed",
    parent: "t-reliability",
    chats: ["product-search-speed", "slow-image-uploads", "staging-database-costs"],
  },
];

/** Subjects of the choices chats made, merged across spellings. */
const subjects: readonly {
  readonly id: string;
  readonly title: string;
  readonly variants: string;
  readonly chats: readonly (readonly [string, "design" | "technology" | "process"])[];
}[] = [
  {
    id: "s-postgres",
    title: "PostgreSQL",
    variants: "Postgres | postgres | PostgreSQL",
    chats: [
      ["invoice-export-queue", "technology"],
      ["rename-billing-tables", "technology"],
      ["staging-database-costs", "technology"],
    ],
  },
  {
    id: "s-refresh",
    title: "Refresh tokens",
    variants: "refresh token | refresh tokens",
    chats: [
      ["sign-in-tokens", "design"],
      ["mobile-keychain-follow-up", "technology"],
    ],
  },
  {
    id: "s-redis",
    title: "Redis",
    variants: "Redis | Redis streams",
    chats: [
      ["invoice-export-queue", "technology"],
      ["product-search-speed", "technology"],
    ],
  },
  {
    id: "s-review",
    title: "Blameless outage reviews",
    variants: "blameless review",
    chats: [["checkout-outage-review", "process"]],
  },
];

/** Chapters the demo's longer chats were noted in: the first message and its summary. */
const chapters: readonly (readonly [string, number, string, number])[] = [
  ["sign-in-tokens", 0, "Why sign-out does not reach other devices, and the choice of tokens", 0],
  ["sign-in-tokens", 3, "Tokens put in place and the decision saved for mobile", 1],
  ["invoice-export-queue", 0, "Three queues weighed; a Postgres jobs table chosen", 0],
];

const ref = (kind: Kind, key: string, scope = ""): Ref => ({ kind, scope, key });
const id = (node: Ref) => JSON.stringify([node.kind, node.scope, node.key]);

function repositoryOf(chat: DemoChat): string {
  return chat.repository.replace(/^https?:\/\//, "").replace(/\.git$/, "") || chat.project;
}

interface Store {
  readonly nodes: Map<string, Node>;
  readonly edges: (Edge & { at: number })[];
}

function build(now: number): Store {
  const nodes = new Map<string, Node>();
  const edges: (Edge & { at: number })[] = [];
  const counted = new Map<string, Set<string>>();
  const put = (node: Node, chat?: string) => {
    const key = id(node);
    const seen = nodes.get(key);
    nodes.set(key, seen ? { ...seen, at: Math.max(seen.at ?? 0, node.at ?? 0) } : node);
    if (chat) {
      const set = counted.get(key) ?? new Set();
      set.add(chat);
      counted.set(key, set);
    }
  };
  const byId = new Map(chats.map((chat) => [chat.id, chat]));
  const chatRef = (chat: DemoChat) => ref("chat", chat.id, chat.machine);
  for (const chat of chats) {
    const at = now - chat.daysAgo * DAY;
    const self = chatRef(chat);
    put({ ...self, label: chat.title, detail: chat.agent, at });
    const project = chatProject(chat);
    const place = ref("project", project.project_key);
    put({ ...place, label: project.project_name, at }, chat.id);
    edges.push({ relation: "in_project", from: self, to: place, at });
    const strongest = new Map<string, (typeof references)[number]>();
    const references = demoReferences(chat);
    for (const row of references) {
      const key = `${row.kind}\n${row.key}`;
      if (!strongest.has(key)) strongest.set(key, row);
    }
    for (const row of strongest.values()) {
      const scoped = row.kind === "commit" || row.kind === "file" ? repositoryOf(chat) : "";
      const target = ref(row.kind, row.key, scoped);
      put({ ...target, label: row.key, detail: scoped || null, at }, chat.id);
      edges.push({
        relation: "references",
        from: self,
        to: target,
        detail: row.relation,
        evidence: { node: chat.machine, chat_id: chat.id, message_id: row.message_id },
        at,
      });
    }
  }
  for (const topic of topics) {
    const self = ref("topic", topic.id);
    for (const chatId of topic.chats ?? []) {
      const chat = byId.get(chatId);
      if (!chat) continue;
      const at = now - chat.daysAgo * DAY;
      put({ ...self, label: topic.title, level: 0, at }, chatId);
      if (topic.parent) {
        const parent = topics.find((item) => item.id === topic.parent);
        put({ ...ref("topic", topic.parent), label: parent?.title ?? null, level: 1, at }, chatId);
      }
      edges.push({
        relation: "in_topic",
        from: chatRef(chat),
        to: self,
        detail: topic.title.toLowerCase(),
        evidence: { node: chat.machine, chat_id: chat.id, message_id: `${chat.id}-0` },
        at,
      });
    }
    if (topic.parent && nodes.has(id(self)))
      edges.push({
        relation: "within",
        from: self,
        to: ref("topic", topic.parent),
        at: nodes.get(id(self))?.at ?? now,
      });
  }
  for (const subject of subjects) {
    const self = ref("subject", subject.id);
    for (const [chatId, kind] of subject.chats) {
      const chat = byId.get(chatId);
      if (!chat) continue;
      const at = now - chat.daysAgo * DAY;
      put({ ...self, label: subject.title, detail: subject.variants, at }, chatId);
      edges.push({
        relation: "choice",
        from: chatRef(chat),
        to: self,
        detail: kind,
        evidence: { node: chat.machine, chat_id: chat.id, message_id: `${chat.id}-2` },
        at,
      });
    }
  }
  for (const [chatId, message, summary, friction] of chapters) {
    const chat = byId.get(chatId);
    if (!chat) continue;
    const at = now - chat.daysAgo * DAY;
    const self = ref("chapter", `${chatId}-${message}`, chat.machine);
    put({ ...self, label: summary, detail: chat.title, friction, at });
    edges.push({
      relation: "chapter_of",
      from: self,
      to: chatRef(chat),
      evidence: { node: chat.machine, chat_id: chatId, message_id: `${chatId}-${message}` },
      at,
    });
  }
  for (const entry of records) {
    const chat = byId.get(entry.source.chat);
    if (!chat) continue;
    const at = now - entry.daysAgo * DAY;
    const self = ref("memory", entry.id, chat.machine);
    put({ ...self, label: entry.statement, detail: `${entry.kind} active`, at });
    edges.push({
      relation: "cites",
      from: self,
      to: chatRef(chat),
      evidence: {
        node: chat.machine,
        chat_id: chat.id,
        message_id: `${chat.id}-${entry.source.message}`,
      },
      at,
    });
  }
  const keys = records.find((entry) => entry.id === "record-key-rotation");
  const tokens = records.find((entry) => entry.id === "record-sign-in-tokens");
  const keysChat = keys && byId.get(keys.source.chat);
  const tokensChat = tokens && byId.get(tokens.source.chat);
  if (keys && tokens && keysChat && tokensChat)
    edges.push({
      relation: "supports",
      from: ref("memory", keys.id, keysChat.machine),
      to: ref("memory", tokens.id, tokensChat.machine),
      at: now - keys.daysAgo * DAY,
    });
  for (const [key, set] of counted) {
    const node = nodes.get(key);
    if (node && node.kind !== "chat") nodes.set(key, { ...node, chats: set.size });
  }
  return { nodes, edges };
}

function kinds(params: URLSearchParams): Kind[] | null {
  const text = params.get("kinds");
  return text ? (text.split(",") as Kind[]) : null;
}

export function demoNeighbourhood(
  params: URLSearchParams,
  now: number,
): Answer<"/api/graph/neighbourhood"> {
  const store = build(now);
  const focus = ref(
    (params.get("kind") ?? "chat") as Kind,
    params.get("key") ?? "",
    params.get("scope") ?? "",
  );
  const center = id(focus);
  const limit = Math.min(50, Math.max(1, Number(params.get("limit") ?? 12)));
  const wanted = kinds(params);
  const groups = new Map<string, { edge: Edge & { at: number }; other: Ref; outward: boolean }[]>();
  for (const edge of store.edges) {
    const outward = id(edge.from) === center;
    if (!outward && id(edge.to) !== center) continue;
    const other = outward ? edge.to : edge.from;
    if (wanted && !wanted.includes(other.kind)) continue;
    const key = `${edge.relation}\n${other.kind}\n${outward}`;
    groups.set(key, [...(groups.get(key) ?? []), { edge, other, outward }]);
  }
  const edges: Edge[] = [];
  const nodes = new Map<string, Node>();
  const more: Wire["GraphMore"][] = [];
  for (const rows of groups.values()) {
    rows.sort((a, b) => b.edge.at - a.edge.at || id(a.other).localeCompare(id(b.other)));
    const kept = rows.slice(0, limit);
    for (const { edge, other } of kept) {
      const { at: _at, ...wire } = edge;
      edges.push(wire);
      const node = store.nodes.get(id(other));
      if (node) nodes.set(id(other), node);
    }
    const [first] = rows;
    if (first && rows.length > limit)
      more.push({
        relation: first.edge.relation,
        kind: first.other.kind,
        outward: first.outward,
        shown: kept.length,
        total: rows.length,
      });
  }
  return {
    focus: store.nodes.get(center) ?? null,
    nodes: [...nodes.values()],
    edges,
    more,
    coverage: [covered("chapter_notes"), covered("topic_hierarchy")],
  };
}

export function demoFind(params: URLSearchParams, now: number): Answer<"/api/graph/find"> {
  const text = (params.get("text") ?? "").trim().toLowerCase();
  const wanted = kinds(params);
  const limit = Math.min(50, Math.max(1, Number(params.get("limit") ?? 20)));
  const found = [...build(now).nodes.values()]
    .filter(
      (node) =>
        text &&
        (node.label ?? "").toLowerCase().includes(text) &&
        (!wanted || wanted.includes(node.kind)),
    )
    .sort((a, b) => (b.chats ?? 0) - (a.chats ?? 0) || (b.at ?? 0) - (a.at ?? 0));
  return { nodes: found.slice(0, limit) };
}
