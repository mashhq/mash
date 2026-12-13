import type { InsightFilters } from "./insightQueries";
import { insightRequest, list, object, text } from "./insights";
import { addDays, dayStart } from "./zoneDays";

export type AnalysisKind =
  | "sql"
  | "repeated_instructions"
  | "recurring_problems"
  | "open_questions"
  | "experiments";
export interface Interpretation {
  readonly kind: string;
  readonly model: string;
  readonly sourceRevision: string;
  readonly analyzed: number;
  readonly matched: number;
  readonly truncated: boolean;
  readonly sql: string | null;
  readonly sources: readonly { readonly id: string; readonly node: string }[];
  readonly groups: readonly {
    readonly title: string;
    readonly summary: string;
    readonly evidence: readonly {
      readonly source_id: string;
      readonly chat_id: string;
      readonly message_id: string;
      readonly quote: string;
    }[];
    readonly measurements: readonly {
      readonly name: string;
      readonly value: number | null;
      readonly unit: string | null;
    }[];
  }[];
}
function count(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    throw new Error("Mash returned an invalid analysis count.");
  return value;
}
export function parseInterpretation(value: unknown): Interpretation {
  const row = object(value);
  if (typeof row.truncated !== "boolean")
    throw new Error("Mash returned an invalid analysis coverage flag.");
  return {
    kind: text(row.kind),
    model: text(row.model),
    sourceRevision: text(row.source_revision),
    analyzed: count(row.analyzed_messages),
    matched: count(row.matched_messages),
    truncated: row.truncated,
    sql: row.sql == null ? null : text(row.sql),
    sources: list(row.sources).map((value) => {
      const source = object(value);
      return { id: text(source.id), node: text(source.node) };
    }),
    groups: list(row.groups).map((value) => {
      const group = object(value);
      return {
        title: text(group.title),
        summary: text(group.summary),
        evidence: list(group.evidence).map((value) => {
          const item = object(value);
          return {
            source_id: text(item.source_id),
            chat_id: text(item.chat_id),
            message_id: text(item.message_id),
            quote: text(item.quote),
          };
        }),
        measurements: list(group.measurements).map((value) => {
          const item = object(value);
          if (
            item.value !== null &&
            (typeof item.value !== "number" || !Number.isFinite(item.value))
          )
            throw new Error("Mash returned an invalid measurement.");
          return {
            name: text(item.name),
            value: item.value,
            unit: item.unit == null ? null : text(item.unit),
          };
        }),
      };
    }),
  };
}
export async function interpretHistory(
  kind: AnalysisKind,
  question: string,
  filters: InsightFilters,
  timeZone: string,
  signal: AbortSignal,
): Promise<Interpretation> {
  // From and Through are whole days in the home time zone.
  const from = filters.since ? dayStart(filters.since, timeZone) : Number.NaN;
  const to = filters.until ? dayStart(addDays(filters.until, 1), timeZone) : Number.NaN;
  return parseInterpretation(
    await insightRequest("interpret", signal, {
      kind,
      question,
      consent: true,
      filters: {
        agents: filters.agent
          ? [filters.agent.startsWith("custom:") ? "custom" : filters.agent]
          : [],
        ...(filters.agent.startsWith("custom:") ? { exporters: [filters.agent.slice(7)] } : {}),
        projects: filters.project ? [filters.project] : [],
        nodes: filters.machine ? [filters.machine] : [],
        ...(Number.isFinite(from) ? { from } : {}),
        ...(Number.isFinite(to) ? { to } : {}),
      },
    }),
  );
}
