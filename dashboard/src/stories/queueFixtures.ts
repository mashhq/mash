// A made-up "Needs you" queue for stories: the demo's memories put in the
// states the demo itself never reaches, as `mash dash` would answer them.
import { parseQueue, type Queue, type Reason } from "../lib/reviewQueue";
import type { Answer, Wire } from "../lib/routes";
import { demoAnswer, now } from "./fixtures";

type Answered = Answer<"/api/records/queue">;
type Entry = Wire["RecordQueueEntry"];

const DAY = 86_400_000;
const saved = demoAnswer("/api/records").records;

/** One of the demo's memories as the queue would carry it. */
function entry(
  index: number,
  change: {
    id?: string;
    statement?: string;
    quote?: string;
    node?: string;
    stale?: boolean;
    icon?: Wire["TopicIcon"];
  } = {},
): Entry {
  const record = saved[index % saved.length];
  if (!record) throw new Error("the demo has no memories");
  return {
    agent: index % 2 ? "codex" : "claude-code",
    valid_from: now - (20 + index * 9) * DAY,
    record: {
      ...record,
      id: change.id ?? `${record.id}-${index}`,
      node_id: change.node ?? record.node_id ?? null,
      revisions: record.revisions.map((revision) => ({
        ...revision,
        recorded_at: now - (18 + index * 9) * DAY,
        evidence_current: !change.stale,
        body: {
          ...revision.body,
          statement: change.statement ?? revision.body.statement,
          ...(change.icon ? { icon: change.icon } : {}),
        },
        evidence: revision.evidence.map((source) => ({
          ...source,
          quote: change.quote ?? source.quote,
        })),
      })),
    },
  };
}

/** The reviews Mash takes of a queued memory, by why it waits. */
const actions: Readonly<Record<Reason, NonNullable<Entry["actions"]>>> = {
  conflict: ["holds", "both_hold"],
  may_conflict: ["holds", "both_hold"],
  unconfirmed: ["keep", "withdraw"],
  source_changed: ["withdraw"],
  unasked_90_days: ["still_holds", "withdraw"],
};
const item = (reason: Reason, ...records: Entry[]): Answered["items"][number] => ({
  reason,
  records: records.map((each) => ({ ...each, actions: actions[reason] })),
  since: now - 3 * DAY,
});

const pair = [
  entry(0, {
    statement: "Storefront caches search results for ten minutes.",
    quote: "Cache search results for ten minutes.",
    icon: "lightning",
  }),
  // A conflict is between two memories one machine saved in one project.
  entry(0, {
    id: "record-search-always-fresh",
    statement: "Storefront never caches search results.",
    quote: "No caching on search, results have to be fresh.",
    icon: "magnifying-glass",
  }),
];

/** One item of each reason, in queue order. */
export const everyReason: Answered = {
  items: [
    item("conflict", ...pair),
    // A possible conflict is found across machines: one subject saved on two.
    item(
      "may_conflict",
      ...pair.map((each, index) => ({
        ...each,
        record: {
          ...each.record,
          id: `${each.record.id}-may`,
          node_id: index ? "desktop" : (each.record.node_id ?? null),
        },
      })),
    ),
    item("unconfirmed", entry(2)),
    item("unconfirmed", entry(3, { node: "desktop" })),
    item("source_changed", entry(4, { stale: true })),
    item("unasked_90_days", entry(5)),
  ],
  total: 6,
  queue_revision: "story-every-reason",
  reviewable: true,
};
export const nothingWaiting: Answered = {
  items: [],
  total: 0,
  queue_revision: "story-empty",
  reviewable: true,
};
/** The same queue on a dashboard that takes no review: other machines can
 * reach it and it has no services configuration. */
export const readOnly: Answered = { ...everyReason, reviewable: false };
/** More waiting than one answer carries. */
export const longQueue: Answered = { ...everyReason, total: 64 };

export const queue: Queue = parseQueue(everyReason);
/** The first item of a reason in the made-up queue. */
export function itemOf(reason: Reason): Queue["items"][number] {
  const found = queue.items.find((each) => each.reason === reason);
  if (!found) throw new Error(`no ${reason} item in the story queue`);
  return found;
}
