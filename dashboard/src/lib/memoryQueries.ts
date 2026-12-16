// What the Insights Memory tab reads: four named queries over the service's
// memory views (`memory_records`, `memory_events`, `memory_reads`,
// `memory_misses`), run through Insights' query route like any SQL, so the
// service scopes, masks and bounds them. An agent can run the same SQL with
// `query_analytics`. Times come back as milliseconds, and the page counts
// days in the home time zone itself. The SQL is in `memory/*.sql`, which the
// history store's own tests check and run (`memory_tests/dashboard.rs` in
// `crates/mash-history/src/history/analytics`).
import { read } from "./api";
import { type InsightQuery, type InsightResult, runInsight } from "./insights";
import confirmations from "./memory/confirmations.sql?raw";
import misses from "./memory/misses.sql?raw";
import reads from "./memory/reads.sql?raw";
import records from "./memory/records.sql?raw";
import type { Scope } from "./scope.svelte";

export const memoryQueries = {
  /** Every saved record at its current revision. */
  records,
  /** How often each record was asked for and shown, by the agent that read it. */
  reads,
  /** When the person last confirmed each record. */
  confirmations,
  /** Recalls that found nothing, newest first. */
  misses,
} as const;

export type MemoryQuestion = keyof typeof memoryQueries;
/** The most rows one of these reads returns; more and the page says so. */
const memoryRowLimit = 5000;

export function memoryQuery(question: MemoryQuestion, scope: Scope): InsightQuery {
  return {
    ...(scope.kind === "node" ? { nodes: [scope.node] } : {}),
    sql: memoryQueries[question],
    parameters: {},
    limits: { max_rows: memoryRowLimit, max_bytes: 4_000_000, timeout_ms: 30_000 },
  };
}

export function runMemory(
  question: MemoryQuestion,
  scope: Scope,
  signal: AbortSignal,
): Promise<InsightResult> {
  return runInsight(memoryQuery(question, scope), signal);
}

/** The service's usage log, as a record's read counts describe it. */
export interface UsageLog {
  /** Whether the service keeps the log; null when it did not say. */
  readonly recording: boolean | null;
  /** The oldest read the log holds, in milliseconds; null when it holds none. */
  readonly since: number | null;
}

/**
 * Whether the service keeps a usage log and since when it counts. The service
 * says so with any record's read counts, so this asks for the newest records'
 * counts and reads it from the first; null when no record is saved.
 */
export async function usageLog(scope: Scope, signal: AbortSignal): Promise<UsageLog | null> {
  const params = new URLSearchParams({ reads: "true" });
  if (scope.kind === "node") params.set("node", scope.node);
  const page = await read("/api/records", params, signal);
  const reads = page.records.find((record) => record.reads)?.reads;
  return reads ? { recording: reads.recording ?? null, since: reads.since ?? null } : null;
}
