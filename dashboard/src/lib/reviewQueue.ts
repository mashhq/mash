// The "Needs you" queue: the memories only the person can settle, each with
// why. Reading it changes nothing; the reader settles an item with a review
// (see `review.ts`) or through their agent.
import { read } from "./api";
import { type NativeRecord, parseRecord } from "./records";
import type { Answer, Wire } from "./routes";
import type { Agent } from "./types";

export type Reason = Wire["RecordQueueReason"];

/** One queued memory, with what its record does not say about itself. */
interface QueueEntry {
  readonly record: NativeRecord;
  /** The agent whose chat first supports it. */
  readonly agent: Agent | null;
  /** Since when its statement holds, when Mash can tell. */
  readonly validFrom: number | null;
  /** The reviews Mash takes of it from this page. */
  readonly actions: readonly ReviewAction[];
}
export type ReviewAction = Wire["RecordReviewAction"];
export type QueuedMemory = QueueEntry;
/** One thing to settle: a memory, or the two memories of a conflict. */
export interface QueueItem {
  readonly reason: Reason;
  readonly records: readonly QueueEntry[];
  readonly since: number;
}
export interface Queue {
  readonly items: readonly QueueItem[];
  /** How many items there are, including any beyond `items`. */
  readonly total: number;
  readonly revision: string;
  /** Whether this dashboard takes a review; otherwise an agent settles them. */
  readonly reviewable: boolean;
}

/** The reasons in the order the queue lists them. */
export const reasons = [
  "conflict",
  "may_conflict",
  "unconfirmed",
  "source_changed",
  "unasked_90_days",
] as const satisfies readonly Reason[];

interface Wording {
  /** The section's heading and the pill on an item. */
  readonly title: string;
  /** What the section's items have in common and what to do about them. */
  readonly about: string;
  /** What the copied prompt asks the agent to settle. */
  readonly ask: string;
  /** The button that copies the prompt. */
  readonly action: string;
}
export const wording: Readonly<Record<Reason, Wording>> = {
  conflict: {
    title: "Conflict",
    about: "Two current memories in one project were linked as saying different things.",
    ask: "conflict: keep one",
    action: "Review with my agent",
  },
  may_conflict: {
    title: "May conflict",
    about:
      "Two current memories in one project, from one machine or two, are about the same thing but may say different things. Mash found them by their words; nobody linked them.",
    ask: "may conflict: keep one, or say both hold",
    action: "Review with my agent",
  },
  unconfirmed: {
    title: "Unconfirmed",
    about: "An agent read these from your words but was not sure. Keep the ones you meant.",
    ask: "unconfirmed: keep, fix or withdraw",
    action: "Review with my agent",
  },
  source_changed: {
    title: "Source changed",
    about:
      "The message these quote changed or is gone. Agents no longer see them until you settle them.",
    ask: "source changed: cite it again, or withdraw",
    action: "Fix with my agent",
  },
  unasked_90_days: {
    title: "Not asked for in 90 days",
    about: "No agent asked for these in 90 days and you have not confirmed them since.",
    ask: "not asked for in 90 days: still holds, or withdraw",
    action: "Review with my agent",
  },
};

function parseEntry(row: Wire["RecordQueueEntry"]): QueueEntry {
  return {
    record: parseRecord(row.record),
    agent: row.agent ?? null,
    validFrom: row.valid_from ?? null,
    actions: row.actions ?? [],
  };
}

export function parseQueue(row: Answer<"/api/records/queue">): Queue {
  const items = row.items.map((item) => ({
    reason: item.reason,
    records: item.records.map(parseEntry),
    since: item.since,
  }));
  // An item without a record, or a record without its current revision,
  // cannot be shown truthfully.
  const whole = items.every(
    (item) =>
      item.records.length > 0 &&
      item.records.every(({ record }) =>
        record.revisions.some((revision) => revision.revision === record.currentRevision),
      ),
  );
  if (!whole)
    throw new Error("Mash returned an invalid review queue. Reload after updating the dashboard.");
  return {
    items,
    total: row.total,
    revision: row.queue_revision,
    reviewable: row.reviewable,
  };
}

/** The queue's items in sections, one per reason that has any, in queue order. */
export function sections(
  items: readonly QueueItem[],
): { readonly reason: Reason; readonly items: readonly QueueItem[] }[] {
  return reasons
    .map((reason) => ({ reason, items: items.filter((item) => item.reason === reason) }))
    .filter((section) => section.items.length > 0);
}

/**
 * What "Review with my agent" copies: the review skill, the item's records
 * and why they wait. A memory's words can be changed only on the machine that
 * saved it, so a prompt for one saved elsewhere says where to run it.
 */
export function reviewPrompt(item: QueueItem, localNode: string): string {
  const ids = item.records.map(({ record }) => record.id).join(" ");
  const elsewhere = [
    ...new Set(
      item.records
        .map(({ record }) => record.node)
        .filter((node) => node && localNode && node !== localNode),
    ),
  ];
  const where = elsewhere.length ? `; saved on ${elsewhere.join(" and ")}: run this there` : "";
  return `/mash:review-memory ${ids} (${wording[item.reason].ask}${where})`;
}

/** The whole queue. It follows live changes, like the list of memories. */
export const queueOptions = {
  queryKey: ["record-queue", "items"] as const,
  queryFn: async ({ signal }: { signal: AbortSignal }) =>
    parseQueue(await read("/api/records/queue", new URLSearchParams(), signal)),
  staleTime: 30_000,
  retry: false,
};
/** Only how many need the person, for the rail and the Memory page. */
export const queueCountOptions = {
  queryKey: ["record-queue", "count"] as const,
  queryFn: async ({ signal }: { signal: AbortSignal }): Promise<number> => {
    const params = new URLSearchParams({ count: "true" });
    const { total } = await read("/api/records/queue", params, signal);
    // An answer without a count marks nothing as waiting.
    return Number.isInteger(total) ? total : 0;
  },
  staleTime: 30_000,
  retry: false,
};
