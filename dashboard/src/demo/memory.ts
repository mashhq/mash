import type { Answer, Wire } from "../lib/routes";
import { chats, localMachine } from "./history";
import { records } from "./records";
import { terms } from "./search";

// The demo's memories as the dashboard's record routes answer them.

const DAY = 86_400_000;
type Entry = (typeof records)[number];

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
  return chats.find((chat) => chat.id === entry.source.chat)?.agent ?? null;
}
/** A memory preserves the identity of the machine that supplied its source. */
export function record(entry: Entry, now: number): Answer<"/api/record"> {
  const details =
    entry.kind === "decision"
      ? {
          kind: entry.kind,
          state: "accepted" as const,
          alternatives: [...(entry.alternatives ?? [])],
          consequences: [...(entry.consequences ?? [])],
        }
      : { kind: entry.kind, state: "active" as const, conditions: [] };
  return {
    id: entry.id,
    owner: "sam",
    node_id: savedOn(entry),
    scope: entry.project ? { kind: "repository", identity: entry.project } : { kind: "personal" },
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
          review: entry.review,
          details,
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
    agent: agentOf(entry),
  };
}
export function recordList(params: URLSearchParams, now: number): Answer<"/api/records"> {
  const wanted = terms(params.get("q") ?? "");
  const kind = params.get("kind");
  const review = params.get("review");
  const chat = params.get("chat");
  const state = params.get("state");
  const node = params.get("node");
  const agent = params.get("agent");
  const asOf = params.get("as_of");
  const current = ["accepted", "active", "current"];
  return {
    records: records
      .filter(
        (entry) =>
          (!node || savedOn(entry) === node) &&
          (!agent || agentOf(entry) === agent) &&
          (!asOf || savedAt(entry, now) <= Number(asOf)) &&
          (!kind || entry.kind === kind) &&
          (!review || entry.review === review) &&
          (!chat || entry.source.chat === chat) &&
          (!state || current.includes(state)) &&
          wanted.every((term) =>
            `${entry.statement} ${entry.rationale}`.toLowerCase().includes(term),
          ),
      )
      .map((entry) => record(entry, now)),
    next_offset: null,
  };
}
