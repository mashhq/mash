import { providerOf } from "../lib/agents";
import type { Answer, Changed, Sent, Wire } from "../lib/routes";
import { chats, localMachine } from "./history";
import { recordReads } from "./memoryInsights";
import { recordProject, scopeOf } from "./projects";
import { records } from "./records";
import { terms } from "./search";

// The demo's memories as the dashboard's record routes answer them.

const DAY = 86_400_000;
type Entry = (typeof records)[number];
type Decided = "keep" | "withdraw";

// The reviews made on this page. The demo keeps nothing: a reload starts over.
const reviews = new Map<string, { readonly action: Decided; readonly at: number }>();
/** Forgets the page's reviews, as a reload does. */
export function resetReviews(): void {
  reviews.clear();
}
const reviewOf = (entry: Entry) =>
  reviews.get(entry.id)?.action === "keep" ? "established" : entry.review;

/** Where a memory was saved: the machine of the chat it quotes. */
function savedOn(entry: Entry): string {
  return chats.find((chat) => chat.id === entry.source.chat)?.machine ?? localMachine;
}
/** Every demo memory still holds, from the moment it was saved. */
function savedAt(entry: Entry, now: number): number {
  return Math.round(now - entry.daysAgo * DAY);
}
/** The agent of the chat a memory quotes. */
function agentOf(entry: Entry): Wire["Provider"] | null {
  const agent = chats.find((chat) => chat.id === entry.source.chat)?.agent;
  return agent ? providerOf(agent) : null;
}
/** The project a memory's scope belongs to, when it names one. */
function projectOf(entry: Entry): { project?: Wire["ProjectReference"] } {
  const project = recordProject(entry, savedOn(entry));
  return project ? { project } : {};
}
/** A memory preserves the identity of the machine that supplied its source. */
export function record(entry: Entry, now: number): Answer<"/api/record"> {
  const decided = reviews.get(entry.id);
  const withdrawn = decided?.action === "withdraw";
  const details =
    entry.kind === "decision"
      ? {
          kind: entry.kind,
          state: withdrawn ? ("withdrawn" as const) : ("accepted" as const),
          alternatives: [...(entry.alternatives ?? [])],
          consequences: [...(entry.consequences ?? [])],
        }
      : {
          kind: entry.kind,
          state: withdrawn ? ("withdrawn" as const) : ("active" as const),
          conditions: [],
        };
  return {
    id: entry.id,
    owner: "sam",
    node_id: savedOn(entry),
    scope: scopeOf(entry),
    ...projectOf(entry),
    current_revision: 1,
    conflicted: false,
    revisions: [
      {
        revision: 1,
        recorded_at: savedAt(entry, now),
        evidence_current: true,
        confirmations: 0,
        confirmation_history: [],
        body: {
          statement: entry.statement,
          rationale: entry.rationale,
          recorded_by: entry.recordedBy,
          effective_at: null,
          review: reviewOf(entry),
          details,
          ...(entry.icon ? { icon: entry.icon } : {}),
        },
        evidence: [
          {
            chat_id: entry.source.chat,
            message_id: `${entry.source.chat}-${entry.source.message}`,
            fingerprint: `demo-${entry.id}`,
            quote: entry.source.quote,
            purpose: "endorsement",
            source_role: "user",
          },
        ],
      },
    ],
    links: [],
    next_before_revision: null,
    next_link_offset: null,
    valid_from: savedAt(entry, now),
    ...(withdrawn && decided ? { valid_until: decided.at } : {}),
    agent: agentOf(entry),
    ...(decided
      ? {
          reviews: [
            {
              action: decided.action,
              reviewed_at: decided.at,
              via: "dashboard" as const,
              reviewer_node: localMachine,
            },
          ],
        }
      : {}),
  };
}
// What the demo's agents recalled in a chat: each memory with the times it
// was asked for and given at the chat's start, as that chat's reads count them.
const recalled: Readonly<Record<string, Readonly<Record<string, readonly [number, number]>>>> = {
  "sign-in-tokens": {
    "record-orders-lock": [1, 1],
    "record-key-rotation": [2, 0],
    "record-export-queue": [0, 1],
  },
};
function recalledReads(entry: Entry, asked: number, injected: number, now: number): Wire["Reads"] {
  return { ...recordReads(entry, now), asked, injected, last_injected_at: null };
}
/** The memories a chat recalled, with its reads, or none. */
function recalledList(chat: string, now: number): Answer<"/api/records"> {
  const reads = recalled[chat] ?? {};
  return {
    records: records.flatMap((entry) => {
      const counted = reads[entry.id];
      if (!counted) return [];
      return [{ ...record(entry, now), reads: recalledReads(entry, ...counted, now) }];
    }),
    next_offset: null,
  };
}
/** Where a ranked search found its words in a memory, strongest first. */
function matched(entry: Entry, wanted: readonly string[]): ("statement" | "rationale" | "quote")[] {
  const holds = (text: string) => wanted.some((term) => text.toLowerCase().includes(term));
  return [
    ...(holds(entry.statement) ? (["statement"] as const) : []),
    ...(holds(entry.rationale) ? (["rationale"] as const) : []),
    ...(holds(entry.source.quote) ? (["quote"] as const) : []),
  ];
}
export function recordList(params: URLSearchParams, now: number): Answer<"/api/records"> {
  const recalledIn = params.get("recalled_in");
  if (recalledIn !== null) return recalledList(recalledIn, now);
  const wanted = terms(params.get("q") ?? "");
  // Ranked, the words may be anywhere in the memory, its quote included, and
  // the best field decides the order; otherwise newest first, as saved.
  const ranked = params.get("ranked") === "true" && wanted.length > 0;
  const chats = (params.get("chats") ?? "").split(",").filter(Boolean);
  const text = (entry: Entry) =>
    `${entry.statement} ${entry.rationale}${ranked ? ` ${entry.source.quote}` : ""}`.toLowerCase();
  const weight = (entry: Entry) =>
    ["statement", "rationale", "quote"].indexOf(matched(entry, wanted)[0] ?? "");
  const kind = params.get("kind");
  const review = params.get("review");
  const chat = params.get("chat");
  const state = params.get("state");
  const node = params.get("node");
  const agent = params.get("agent");
  const asOf = params.get("as_of");
  const project = params.get("project");
  const current = ["accepted", "active", "current"];
  return {
    records: records
      .filter(
        (entry) =>
          (!node || savedOn(entry) === node) &&
          (!project || recordProject(entry, savedOn(entry))?.key === project) &&
          (!agent || agentOf(entry) === agent) &&
          (!asOf || savedAt(entry, now) <= Number(asOf)) &&
          (!kind || entry.kind === kind) &&
          (!review || reviewOf(entry) === review) &&
          (!chat || entry.source.chat === chat) &&
          (!chats.length || chats.includes(entry.source.chat)) &&
          (!state || current.includes(state)) &&
          wanted.every((term) => text(entry).includes(term)),
      )
      .sort((a, b) => (ranked ? weight(a) - weight(b) : 0))
      .map((entry) => ({
        ...record(entry, now),
        ...(ranked ? { matched: matched(entry, wanted) } : {}),
        ...(params.get("reads") === "true" ? { reads: recordReads(entry, now) } : {}),
      })),
    next_offset: null,
  };
}

const waiting = (): Entry[] =>
  records
    .filter((entry) => entry.review === "candidate" && !reviews.has(entry.id))
    .sort((a, b) => a.daysAgo - b.daysAgo);
const revisionOf = (entries: readonly Entry[]): string =>
  `demo-${entries.map((entry) => entry.id).join("-")}`;

/** What waits for the reader in the demo: the memories nobody has confirmed,
 * newest first. A count carries the number without the records. */
export function recordQueue(params: URLSearchParams, now: number): Answer<"/api/records/queue"> {
  const queued = waiting();
  const saved = (entry: Entry): number => Math.round(now - entry.daysAgo * DAY);
  return {
    items: params.has("count")
      ? []
      : queued.map((entry) => ({
          reason: "unconfirmed" as const,
          since: saved(entry),
          records: [
            {
              record: record(entry, now),
              agent: agentOf(entry),
              valid_from: saved(entry),
              actions: ["keep" as const, "withdraw" as const],
            },
          ],
        })),
    total: queued.length,
    queue_revision: revisionOf(queued),
    reviewable: true,
  };
}

/** A review of a waiting memory, kept for this page only. `null` is a queue
 * the page no longer shows, or a review the demo has no item for. */
export function review(
  sent: Sent<"/api/records/review">,
  now: number,
): Changed<"/api/records/review"> | null {
  const entry = waiting().find((each) => each.id === sent.record.id);
  if (!entry || sent.queue_revision !== revisionOf(waiting())) return null;
  if (sent.action !== "keep" && sent.action !== "withdraw") return null;
  reviews.set(entry.id, { action: sent.action, at: now });
  return { record_id: entry.id, revision: 1, related: null, reused: false };
}
