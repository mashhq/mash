// The memory the demo's month settled: the demo's own records, each citing
// the message it quotes, counted by project as the Insights runtime counts.
import type { Wire } from "../lib/routes";
import { chats, localMachine } from "./history";
import { records } from "./records";
import { quote } from "./reflectionRefs";

type Cited = Wire["CitedRecord"];
const DAY = 86_400_000;
/** A repository's last part without `.git`, as the runtime names a record's project. */
const named = (repository: string): string =>
  (repository.split("/").pop() ?? repository).replace(/\.git$/, "");

/** A demo record as a reflection cites it, saved on a day of the period. */
export function citedRecord(entry: (typeof records)[number], periodStart: string): Cited {
  const chat = chats.find((item) => item.id === entry.source.chat);
  const evidence = quote(entry.source.chat, entry.source.message, entry.source.quote);
  return {
    source_id: evidence.source_id,
    node: chat?.machine ?? localMachine,
    record_id: entry.id,
    kind: entry.kind,
    statement: entry.statement,
    truncated: false,
    project: entry.project ? named(entry.project) : null,
    agent: chat?.agent ?? null,
    saved_at: new Date(
      Date.parse(periodStart) + Math.round(28 - (entry.daysAgo % 28)) * DAY,
    ).toISOString(),
    evidence,
    icon: entry.icon ?? null,
  };
}

/** The three demo memories agents asked for most, with made-up counts. */
function leanedOn(cited: readonly Cited[]): Wire["LeanedOn"][] {
  const asked: readonly (readonly [string, number, readonly string[]])[] = [
    ["record-orders-lock", 14, ["claude-code", "codex", "opencode"]],
    ["record-export-queue", 9, ["claude-code", "codex"]],
    ["record-sign-in-tokens", 3, ["claude-code"]],
  ];
  return asked.flatMap(([id, times, agents]) => {
    const record = cited.find((item) => item.record_id === id);
    return record ? [{ record, asked: times, agents: [...agents] }] : [];
  });
}

export function reflectionMemory(periodStart: string): Wire["MemoryFacts"] {
  const cited = records.map((entry) => citedRecord(entry, periodStart));
  const names = [...new Set(cited.map((record) => record.project ?? null))];
  const settled = names
    .map((name) => {
      const held = cited.filter((record) => (record.project ?? null) === name);
      return { name, records: held.length, example: held[0] as Cited };
    })
    .sort((left, right) => right.records - left.records);
  return {
    kind: "reflection_memory",
    saved: cited.length,
    standing: cited.length,
    settled,
    changed_mind: [],
    changes: 0,
    ended: [],
    endings: 0,
    leaned_on: leanedOn(cited),
  };
}
