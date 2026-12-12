// The rows the Insights Memory tab reads (memoryQueries.ts), as the page
// holds them: every saved record, how often each was read and by which agent,
// when each was last confirmed, and the recalls that found nothing.
import type { InsightResult, Scalar } from "./insights";

export interface SavedRecord {
  /** The record across machines: its source and its ID. */
  readonly key: string;
  readonly node: string;
  readonly id: string;
  readonly kind: string;
  readonly statement: string;
  /** What it is saved for: a project's name, "Personal" or "A chat". */
  readonly project: string;
  readonly state: string | null;
  readonly review: string | null;
  readonly savedAt: number;
  /** When its current revision was recorded. */
  readonly recordedAt: number;
}
export interface ReadCount {
  readonly key: string;
  readonly agent: string | null;
  readonly asked: number;
  readonly shown: number;
  readonly lastAskedAt: number | null;
}
export interface Miss {
  readonly at: number;
  readonly tool: string;
  /** False when Mash's plugin made the recall for the agent. */
  readonly asked: boolean;
  readonly project: string;
  readonly agent: string | null;
  readonly chat: string | null;
  readonly node: string;
}
/** Everything the tab read. */
export interface MemoryData {
  readonly records: readonly SavedRecord[];
  readonly reads: readonly ReadCount[];
  /** When each record was last confirmed, by record key. */
  readonly confirmed: ReadonlyMap<string, number>;
  readonly misses: readonly Miss[];
  /** A read stopped at its row limit, so counts may be short. */
  readonly truncated: boolean;
}

type Row = Readonly<Record<string, Scalar>>;
function rows(result: InsightResult): readonly Row[] {
  return result.rows.map((row) =>
    Object.fromEntries(result.columns.map((column, index) => [column.name, row[index] ?? null])),
  );
}
const text = (value: Scalar | undefined): string | null =>
  typeof value === "string" && value.length ? value : null;
const number = (value: Scalar | undefined): number | null =>
  typeof value === "number" && Number.isFinite(value) ? value : null;
const key = (row: Row): string => JSON.stringify([row.source_id, row.record_id ?? row.id ?? null]);

/** Use resolved names; distinct keys with the same name must stay separate. */
function projectLabels(held: readonly Row[]): (row: Row) => string {
  const keys = new Map<string, Set<string>>();
  for (const row of held) {
    const [key, name] = [text(row.project_key), text(row.project_name)];
    if (key !== null && name !== null) {
      const named = keys.get(name) ?? new Set<string>();
      named.add(key);
      keys.set(name, named);
    }
  }
  return (row) => {
    const [key, name] = [text(row.project_key), text(row.project_name)];
    if (key !== null && name !== null)
      return (keys.get(name)?.size ?? 0) > 1 ? `${name} (${key})` : name;
    return projectName(text(row.scope_kind), text(row.project));
  };
}

/** A project's address or path as its last part, as repositories are named. */
function projectName(scope: string | null, project: string | null): string {
  if (scope === "personal") return "Personal";
  if (scope === "chat") return "A chat";
  const name = (project ?? "")
    .replace(/[\\/]+$/, "")
    .split(/[\\/]/)
    .pop()
    ?.replace(/\.git$/, "");
  return name || "No project";
}

export function memoryData(results: {
  readonly records: InsightResult;
  readonly reads: InsightResult | null;
  readonly confirmations: InsightResult | null;
  readonly misses: InsightResult | null;
}): MemoryData {
  const label = projectLabels([...rows(results.records), ...rows(results.misses ?? empty)]);
  const records = rows(results.records).flatMap((row): SavedRecord[] => {
    const [node, id, savedAt] = [text(row.node_id), text(row.record_id), number(row.saved_at)];
    if (node === null || id === null || savedAt === null) return [];
    return [
      {
        key: key(row),
        node,
        id,
        kind: text(row.kind) ?? "note",
        statement: text(row.statement) ?? "",
        project: label(row),
        state: text(row.state),
        review: text(row.review),
        savedAt,
        recordedAt: number(row.recorded_at) ?? savedAt,
      },
    ];
  });
  const reads = rows(results.reads ?? empty).map(
    (row): ReadCount => ({
      key: key(row),
      agent: text(row.agent),
      asked: number(row.asked) ?? 0,
      shown: number(row.shown) ?? 0,
      lastAskedAt: number(row.last_asked_at),
    }),
  );
  const confirmed = new Map<string, number>();
  for (const row of rows(results.confirmations ?? empty)) {
    const at = number(row.confirmed_at);
    if (at !== null) confirmed.set(key(row), at);
  }
  // The dashboard's own searches are not an agent finding nothing.
  const misses = rows(results.misses ?? empty).flatMap((row): Miss[] => {
    const [at, tool, node] = [number(row.read_at), text(row.tool), text(row.node_id)];
    if (at === null || tool === null || node === null || tool === "dashboard") return [];
    return [
      {
        at,
        tool,
        asked: row.asked === true,
        project: label(row),
        agent: text(row.agent),
        chat: text(row.chat_id),
        node,
      },
    ];
  });
  return {
    records,
    reads,
    confirmed,
    misses,
    truncated: [results.records, results.reads, results.confirmations, results.misses].some(
      (result) => result?.truncated === true,
    ),
  };
}
const empty: InsightResult = {
  columns: [],
  rows: [],
  truncated: false,
  warnings: [],
  visualization: null,
  provenance: { source_revision: "", sources: [], sql: "", parameters: {}, executed_at: "" },
};
