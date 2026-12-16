// The demo's answers to the Insights Memory tab: the demo's own memories with
// made-up reads, as the service's memory views and usage log would give them.
import type { InsightResult, Scalar } from "../lib/insights";
import { memoryQueries } from "../lib/memoryQueries";
import type { Wire } from "../lib/routes";
import { chats, localMachine } from "./history";
import { places } from "./places";
import { records } from "./records";

const DAY = 86_400_000;
type Entry = (typeof records)[number];
/** The demo's usage log began five weeks ago. */
const LOG_DAYS = 35;
/** Made-up reads of each memory: who asked how often, how often the plugin showed it, and when last. */
const reads: Readonly<
  Record<
    string,
    { asked: readonly (readonly [string, number])[]; shown: number; lastDaysAgo: number }
  >
> = {
  "record-sign-in-tokens": { asked: [["claude-code", 3]], shown: 2, lastDaysAgo: 0.05 },
  "record-export-queue": {
    asked: [
      ["claude-code", 6],
      ["codex", 3],
    ],
    shown: 11,
    lastDaysAgo: 0.4,
  },
  "record-orders-lock": {
    asked: [
      ["codex", 8],
      ["claude-code", 5],
      ["opencode", 1],
    ],
    shown: 30,
    lastDaysAgo: 1.2,
  },
  "record-refund-cents": { asked: [["claude-code", 2]], shown: 9, lastDaysAgo: 6 },
  "record-key-rotation": { asked: [], shown: 4, lastDaysAgo: 0 },
};
/** Made-up recalls that found nothing: days ago, project, agent, chat, and whether an agent asked. */
const misses: readonly (readonly [number, string | null, string, string, boolean])[] = [
  [0.02, places.mobile.repository, "codex", "mobile-keychain-follow-up", false],
  [0.02, places.mobile.repository, "codex", "mobile-keychain-follow-up", true],
  [4.2, places.mobile.repository, "cursor", "offline-cart", false],
  [7.5, places.mobile.repository, "opencode", "notification-permissions", false],
  [11.3, places.storefront.repository, "cursor", "product-search-speed", true],
];

const machineOf = (entry: Entry): string =>
  chats.find((chat) => chat.id === entry.source.chat)?.machine ?? localMachine;

/** A demo memory's read counts, as `/api/record` answers them. */
export function recordReads(entry: Entry, now: number): Wire["Reads"] {
  const read = reads[entry.id];
  const asked = read?.asked ?? [];
  const total = asked.reduce((sum, [, count]) => sum + count, 0);
  return {
    asked: total,
    injected: read?.shown ?? 0,
    last_asked_at: total && read ? Math.round(now - read.lastDaysAgo * DAY) : null,
    last_injected_at: null,
    agents: asked.map(([agent]) => agent).sort(),
    recording: true,
    since: now - LOG_DAYS * DAY,
  };
}

function result(
  names: readonly string[],
  rows: Scalar[][],
  sql: string,
  now: number,
): InsightResult {
  return {
    columns: names.map((name, index) => ({
      name,
      type: rows.some((row) => typeof row[index] === "number") ? "BIGINT" : "TEXT",
    })),
    rows,
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: {
      source_revision: "demo-history-1",
      sources: [],
      sql,
      parameters: {},
      executed_at: new Date(now).toISOString(),
    },
  };
}

/** The demo's answer to one of the Memory tab's queries; null for any other SQL. */
export function memoryInsightDemo(sql: string, now: number): InsightResult | null {
  const source = (entry: Entry) => `demo-${machineOf(entry)}`;
  if (sql === memoryQueries.records)
    return result(
      [
        "source_id",
        "node_id",
        "record_id",
        "kind",
        "statement",
        "scope_kind",
        "project",
        "state",
        "review",
        "saved_at",
        "recorded_at",
      ],
      [...records]
        .sort((left, right) => right.daysAgo - left.daysAgo)
        .map((entry) => {
          const saved = Math.round(now - entry.daysAgo * DAY);
          return [
            source(entry),
            machineOf(entry),
            entry.id,
            entry.kind,
            entry.statement,
            entry.project ? "repository" : "personal",
            entry.project,
            entry.kind === "decision" ? "accepted" : "active",
            entry.review,
            saved,
            saved,
          ];
        }),
      sql,
      now,
    );
  if (sql === memoryQueries.reads)
    return result(
      ["source_id", "record_id", "agent", "asked", "shown", "last_asked_at"],
      records.flatMap((entry) => {
        const read = reads[entry.id];
        if (!read) return [];
        const last = Math.round(now - read.lastDaysAgo * DAY);
        return [
          ...read.asked.map(([agent, count]): Scalar[] => [
            source(entry),
            entry.id,
            agent,
            count,
            0,
            last,
          ]),
          ...(read.shown ? [[source(entry), entry.id, null, 0, read.shown, null] as Scalar[]] : []),
        ];
      }),
      sql,
      now,
    );
  if (sql === memoryQueries.confirmations)
    return result(["source_id", "record_id", "confirmed_at"], [], sql, now);
  if (sql === memoryQueries.misses)
    return result(
      ["read_at", "tool", "asked", "scope_kind", "project", "agent", "chat_id", "node_id"],
      misses.map(([daysAgo, project, agent, chat, asked]) => [
        Math.round(now - daysAgo * DAY),
        asked ? "recall" : "session_start",
        asked,
        project ? "repository" : "personal",
        project,
        agent,
        chat,
        chats.find((item) => item.id === chat)?.machine ?? localMachine,
      ]),
      sql,
      now,
    );
  return null;
}
