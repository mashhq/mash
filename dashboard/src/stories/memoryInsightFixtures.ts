// Made-up memory for the Insights Memory tab's stories: records in five
// projects over fourteen weeks, the reads a usage log would hold of them and
// a few recalls that found nothing. Nothing here is real history.
import type { InsightResult, Scalar } from "../lib/insights";
import type { UsageLog } from "../lib/memoryQueries";
import { type MemoryData, memoryData } from "../lib/memoryRows";

const DAY = 86_400_000;
/** The moment the stories are told at: noon on December 9, 2026, UTC. */
export const memoryNow = Date.UTC(2026, 11, 9, 12);
const at = (daysAgo: number): number => Math.round(memoryNow - daysAgo * DAY);

function result(names: readonly string[], rows: Scalar[][]): InsightResult {
  return {
    columns: names.map((name) => ({ name, type: "TEXT" })),
    rows,
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: { source_revision: "", sources: [], sql: "", parameters: {}, executed_at: "" },
  };
}

const repository = (name: string) => `https://github.com/example/${name}.git`;
/** Statement, project (null is personal), kind, days since saved, state. */
const saved: readonly (readonly [string, string | null, string, number, string?])[] = [
  ["Explain the plan before a change that touches more than three files.", null, "preference", 92],
  [
    "Sign-in uses fifteen-minute access tokens with a refresh token held by the server.",
    "atlas",
    "decision",
    86,
  ],
  ["Atlas deploys from the release branch.", "atlas", "decision", 85, "superseded"],
  ["The staging database resets every Monday at 06:00 UTC.", "orchard", "note", 79],
  ["Use pnpm for every JavaScript package.", null, "preference", 71],
  ["Beacon charts start their value axis at zero.", "beacon", "preference", 70],
  ["Uploads over 50 MB go straight to object storage.", "beacon", "decision", 64],
  ["Orchard keeps prices as whole cents.", "orchard", "decision", 63],
  [
    "Northstar's importer skips rows it cannot parse and reports them.",
    "northstar",
    "decision",
    57,
  ],
  ["Beacon sends a weekly summary email.", "beacon", "decision", 50, "withdrawn"],
  ["Atlas migrations never lock the orders table.", "atlas", "preference", 44],
  ["Beacon stops reading the old export format on January 15.", "beacon", "decision", 37],
  ["Orchard's nightly job runs after the staging reset.", "orchard", "note", 36],
  ["Northstar names feature flags after the ticket.", "northstar", "preference", 30],
  ["Atlas deploys from main once the checks pass.", "atlas", "decision", 21],
  ["Atlas keeps one changelog entry for each release.", "atlas", "note", 20],
  ["Orchard rounds refunds half-even.", "orchard", "decision", 15],
  ["Run the formatter before every commit.", null, "preference", 9],
  ["Northstar exports are CSV with a header row.", "northstar", "decision", 8],
  ["Beacon's map tiles are cached for a day.", "beacon", "note", 2],
];
const id = (index: number) => `record-${String(index + 1).padStart(2, "0")}`;
const recordRows: Scalar[][] = saved.map(([statement, project, kind, daysAgo, state], index) => [
  "source-laptop",
  "laptop",
  id(index),
  kind,
  statement,
  project ? "repository" : "personal",
  project ? repository(project) : null,
  state ?? (kind === "decision" ? "accepted" : "active"),
  "established",
  at(daysAgo),
  at(daysAgo),
]);
/** Record number, agent, times asked, times shown by the plugin, days since last asked. */
const read: readonly (readonly [number, string | null, number, number, number])[] = [
  [1, "claude-code", 8, 0, 1],
  [1, "codex", 4, 0, 3],
  [1, "opencode", 2, 0, 6],
  [1, null, 0, 41, 0],
  [2, "claude-code", 6, 0, 2],
  [2, "codex", 3, 0, 9],
  [4, "claude-code", 3, 0, 4],
  [4, "codex", 2, 0, 12],
  [4, "opencode", 1, 0, 20],
  [5, "claude-code", 2, 0, 5],
  [5, "codex", 3, 0, 2],
  [5, null, 0, 17, 0],
  [15, "claude-code", 1, 0, 7],
  [15, "codex", 2, 0, 3],
  [12, "claude-code", 1, 0, 44],
  [12, "codex", 2, 0, 38],
  [6, "claude-code", 3, 0, 52],
  [7, "codex", 1, 0, 61],
  [7, "opencode", 2, 0, 47],
  [17, "mash-cli", 1, 0, 11],
];
const readRows: Scalar[][] = read.map(([record, agent, asked, shown, daysAgo]) => [
  "source-laptop",
  id(record - 1),
  agent,
  asked,
  shown,
  asked ? at(daysAgo) : null,
]);
/** Days ago, project, agent, chat, whether an agent asked. */
const missed: readonly (readonly [number, string | null, string, string, boolean])[] = [
  [0.5, "lantern", "claude-code", "chat-lantern-1", false],
  [1.5, "lantern", "claude-code", "chat-lantern-2", false],
  [2.5, "lantern", "codex", "chat-lantern-3", true],
  [6, "lantern", "codex", "chat-lantern-4", false],
  [3, "northstar", "codex", "chat-northstar-1", true],
  [12, null, "claude-code", "chat-personal-1", true],
];
const missRows: Scalar[][] = missed.map(([daysAgo, project, agent, chat, asked]) => [
  at(daysAgo),
  asked ? "recall" : "session_start",
  asked,
  project ? "repository" : "personal",
  project ? repository(project) : null,
  agent,
  chat,
  "laptop",
]);

const names = {
  records: [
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
  reads: ["source_id", "record_id", "agent", "asked", "shown", "last_asked_at"],
  confirmations: ["source_id", "record_id", "confirmed_at"],
  misses: ["read_at", "tool", "asked", "scope_kind", "project", "agent", "chat_id", "node_id"],
} as const;

function data(parts: {
  records?: Scalar[][];
  reads?: Scalar[][];
  misses?: Scalar[][];
}): MemoryData {
  return memoryData({
    records: result(names.records, parts.records ?? recordRows),
    reads: result(names.reads, parts.reads ?? readRows),
    // The person confirmed the oldest record three weeks ago.
    confirmations: result(names.confirmations, [["source-laptop", id(0), at(21)]]),
    misses: result(names.misses, parts.misses ?? missRows),
  });
}

/** Fourteen weeks of memory with a usage log that covers them. */
export const memoryFull = data({});
/** The same memory when nothing has read it and no recall came back empty. */
export const memoryUnread = data({ reads: [], misses: [] });
/** A memory of two records saved this week. */
export const memoryNew = data({ records: recordRows.slice(-2), reads: [], misses: [] });
export const memoryNone = data({ records: [], reads: [], misses: [] });

/** A log that reaches back past 90 days, so quiet records can be told. */
export const logCovering: UsageLog = { recording: true, since: at(120) };
/** A log that began nine days ago. */
export const logYoung: UsageLog = { recording: true, since: at(9) };
export const logEmpty: UsageLog = { recording: true, since: null };
export const logOff: UsageLog = { recording: false, since: null };
