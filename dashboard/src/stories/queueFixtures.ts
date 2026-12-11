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

const item = (reason: Reason, ...records: Entry[]): Answered["items"][number] => ({
  reason,
  records,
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
    item(
      "may_conflict",
      ...pair.map((each) => ({ ...each, record: { ...each.record, id: `${each.record.id}-may` } })),
    ),
    item("unconfirmed", entry(2)),
    item("unconfirmed", entry(3, { node: "desktop" })),
    item("source_changed", entry(4, { stale: true })),
    item("unasked_90_days", entry(5)),
  ],
  total: 6,
  queue_revision: "story-every-reason",
};
export const nothingWaiting: Answered = { items: [], total: 0, queue_revision: "story-empty" };
/** More waiting than one answer carries. */
export const longQueue: Answered = { ...everyReason, total: 64 };

export const queue: Queue = parseQueue(everyReason);
/** The first item of a reason in the made-up queue. */
export function itemOf(reason: Reason): Queue["items"][number] {
  const found = queue.items.find((each) => each.reason === reason);
  if (!found) throw new Error(`no ${reason} item in the story queue`);
  return found;
}
