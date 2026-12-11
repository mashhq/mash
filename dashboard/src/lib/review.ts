// A review: the reader's decision about a queued memory, sent from this page.
// It is the one change the dashboard makes to memory. It states the revision
// of the memory and of the queue the page showed, so a page that is out of
// date is refused; nothing here sends a request twice by itself.

import type { NativeRecord } from "./records";
import type { QueuedMemory, ReviewAction } from "./reviewQueue";
import type { Sent, Wire } from "./routes";
import { check } from "./session.svelte";
import { send } from "./transport";

/** One decision: the memory, what was decided, and the other memory of a pair. */
export interface Decision {
  readonly action: ReviewAction;
  readonly record: NativeRecord;
  readonly other?: NativeRecord;
}
/** Sends a decision; `operation` names the click, and is reused to try again. */
export type Decide = (decision: Decision, operation: string) => Promise<void>;

/** A review Mash did not take. `stale` means the page was out of date. */
export class ReviewRefused extends Error {
  constructor(
    message: string,
    readonly stale: boolean,
  ) {
    super(message);
    this.name = "ReviewRefused";
  }
}

const target = (record: NativeRecord) => ({ id: record.id, revision: record.currentRevision });

export async function sendReview(
  decision: Decision,
  operation: string,
  queueRevision: string,
): Promise<void> {
  const body: Sent<"/api/records/review"> = {
    operation_id: operation,
    record: { node_id: decision.record.node || null, ...target(decision.record) },
    action: decision.action,
    related: decision.other ? target(decision.other) : null,
    queue_revision: queueRevision,
  };
  const response = await send("/api/records/review", {
    method: "POST",
    cache: "no-store",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(45_000),
  }).catch(() => {
    // Whether it arrived is not known; the same operation is safe to send again.
    throw new ReviewRefused("Mash did not answer.", false);
  });
  if (response.ok) return;
  if (response.status === 401) void check();
  let detail = "";
  try {
    detail = ((await response.json()) as Wire["Failure"]).error.message;
  } catch {
    /* A failure without a reason keeps the plain line. */
  }
  throw new ReviewRefused(detail, response.status === 409);
}

/** The button for a review; "This one holds" sits on a memory of a pair. */
export const actionLabel: Readonly<Record<ReviewAction, string>> = {
  keep: "Keep",
  still_holds: "Keep",
  withdraw: "Withdraw",
  holds: "This one holds",
  both_hold: "Both hold",
};
/** What the page says once a review is saved. */
export const settled: Readonly<Record<ReviewAction, string>> = {
  keep: "Kept. Agents on every machine will see it.",
  still_holds: "Kept. It will not come back here for 90 days.",
  withdraw: "Withdrawn. Agents no longer see it.",
  holds: "Settled. The other memory is withdrawn.",
  both_hold: "Both stay. They will not be reported as conflicting unless one changes.",
};
/** The reviews that take something out of what agents see, and so ask first. */
export function confirms(action: ReviewAction): boolean {
  return action === "withdraw" || action === "holds";
}
/** The reviews of one memory, in the order their buttons stand. */
export function offered(entry: QueuedMemory): readonly ReviewAction[] {
  const order: readonly ReviewAction[] = ["keep", "still_holds", "withdraw"];
  return order.filter((action) => entry.actions.includes(action));
}
/** Whether "This one holds" and "Both hold" are offered for a pair. */
export function pairOffers(
  records: readonly QueuedMemory[],
  action: "holds" | "both_hold",
): boolean {
  return records.length === 2 && records.every((entry) => entry.actions.includes(action));
}

/**
 * What "Forget" copies. Removing a memory deletes its quotes for good, so it
 * stays with the agent, which shows the memory and asks before it removes it.
 */
export function forgetPrompt(record: NativeRecord, localNode: string): string {
  const where =
    record.node && localNode && record.node !== localNode
      ? ` (saved on ${record.node}: run this there)`
      : "";
  return `/mash:forget the memory ${record.id}${where}`;
}
