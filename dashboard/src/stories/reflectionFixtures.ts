// The demo's monthly reflection in each state a story shows, read through
// the same parser the dashboard reads `mash dash` with. Made up throughout.
import { records } from "../demo/records";
import { reflectionContext } from "../demo/reflection";
import { citedRecord, reflectionMemory } from "../demo/reflectionMemory";
import { reflectionWriteup } from "../demo/reflectionWriteup";
import { parseReflection } from "../lib/api";
import { monthSources } from "../lib/reflectionCharts";
import type { Facts } from "../lib/reflectionFacts";
import { defaultPeriod, periodChoices } from "../lib/reflectionPeriod";

/** A fixed day, so a story's months never move. */
export const reflectionChoices = periodChoices(Date.UTC(2026, 11, 9, 12), "UTC");
export const reflectionPeriod = defaultPeriod(reflectionChoices);
const wirePeriod = {
  start: reflectionPeriod.start,
  end: reflectionPeriod.end,
  time_zone: reflectionPeriod.timeZone,
};
const context = reflectionContext(wirePeriod);

const written = reflectionWriteup(wirePeriod);
export const reflectionCurrent = parseReflection({
  context,
  writeup: written,
  writeup_state: "current",
  stale_reason: null,
  saved_at: wirePeriod.end,
});
export const reflectionNone = parseReflection({
  context,
  writeup: null,
  writeup_state: "none",
  stale_reason: null,
  saved_at: null,
});
/** The month in progress, being written by Mashy. */
export const reflectionWriting = parseReflection({
  context,
  writeup: null,
  writeup_state: "none",
  stale_reason: null,
  saved_at: null,
  writing: { state: "writing", attempt: "story-month", started_at: wirePeriod.end },
});
export const reflectionStale = parseReflection({
  context,
  writeup: written,
  writeup_state: "stale",
  stale_reason: "history_changed",
  saved_at: wirePeriod.end,
});

/** What a month without the Insights runtime counts with SQL alone. */
export const reflectionSqlFacts: Facts = {
  busiestWeekday: "tuesday",
  peakHour: null,
  daysActive: 18,
  daysInPeriod: 30,
  prompts: 812,
  repositories: [
    { name: "billing-service", share: 0.39 },
    { name: "storefront", share: 0.32 },
    { name: "mobile-app", share: 0.2 },
    { name: "infra", share: 0.09 },
  ],
  agents: [
    { name: "claude-code", share: 0.46 },
    { name: "codex", share: 0.31 },
    { name: "cursor", share: 0.23 },
  ],
  machines: [
    { name: "laptop", share: 0.54 },
    { name: "workstation", share: 0.46 },
  ],
};

/** The runtime's absence as the server words it. */
export const runtimeMissingMessage =
  "The Mash server has no Insights runtime running, so it cannot read this month's chats.";

/** The machines the month's charts cover: those its reflection read. */
export const reflectionSources = monthSources(context);
/** The writeup's topics in the order the page lists them, which colours the map. */
export const reflectionMapTopics = [...written.topics].sort(
  (a, b) => (b.share ?? -1) - (a.share ?? -1),
);
/** A machine with no history, for a chart's empty state. */
export const emptySources = [{ id: "demo-nowhere", node: "nowhere" }];

/** The memory the demo's month settled, as "What you settled" shows it. */
export const settledMemory = reflectionMemory(wirePeriod.start);
const cite = (id: string) => {
  const entry = records.find((item) => item.id === id);
  if (!entry) throw new Error(`The demo has no record ${id}.`);
  return citedRecord(entry, wirePeriod.start);
};
const queue = cite("record-export-queue");
/** The same month with a decision replaced and a preference withdrawn. */
export const settledChanged: typeof settledMemory = {
  ...settledMemory,
  standing: settledMemory.saved - 1,
  changed_mind: [
    {
      was: { ...queue, statement: "Invoice exports run as background jobs on Redis streams." },
      now: queue,
      changed_at: queue.saved_at,
    },
  ],
  changes: 1,
  ended: [
    {
      record: { ...cite("record-brand-orange"), evidence: null },
      ended_at: queue.saved_at,
    },
  ],
  endings: 1,
};
/** A quiet month: one memory saved, and more replaced than the page lists. */
export const settledOne: typeof settledMemory = {
  ...settledChanged,
  saved: 1,
  standing: 1,
  settled: settledMemory.settled.slice(0, 1).map((project) => ({ ...project, records: 1 })),
  changes: 7,
};
