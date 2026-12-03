import { queryOptions } from "@tanstack/svelte-query";
import {
  type ChartSpec,
  type InsightResult,
  insightRequest,
  list,
  object,
  parseChart,
  parseParameters,
  parseResult,
  type Scalar,
  text,
} from "./insights";
import { stableRead } from "./queries";

type ReportPeriod =
  | { readonly mode: "fixed"; readonly start: string; readonly end: string }
  | { readonly mode: "rolling"; readonly days: number };
interface ReportDefinition {
  readonly scope: "local" | "shared";
  readonly name: string;
  readonly collection: string;
  readonly sql: string;
  readonly parameters: Readonly<Record<string, Scalar>>;
  readonly period: ReportPeriod | null;
  readonly time_zone: string;
  readonly chart: ChartSpec | null;
  readonly show_legend: boolean;
  readonly refresh: "manual" | "on_open";
}
export interface SavedReport {
  readonly id: string;
  readonly revision: number;
  readonly created_at: string;
  readonly updated_at: string;
  readonly definition: ReportDefinition;
  readonly result: InsightResult | null;
  readonly needs_refresh: boolean;
}
export type ReportAction =
  | { readonly action: "list" }
  | { readonly action: "get"; readonly id: string }
  | {
      readonly action: "save";
      readonly definition: ReportDefinition;
      readonly id?: string;
      readonly expected_revision?: number;
    }
  | {
      readonly action: "delete" | "refresh";
      readonly id: string;
      readonly expected_revision: number;
    }
  | {
      readonly action: "duplicate";
      readonly id: string;
      readonly expected_revision: number;
      readonly name: string;
    };

function integer(value: unknown): number {
  if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 1)
    throw new Error("Mash returned an invalid report revision or period.");
  return value;
}
function flag(value: unknown): boolean {
  if (typeof value !== "boolean") throw new Error("Mash returned an invalid report setting.");
  return value;
}
function period(value: unknown): ReportPeriod | null {
  if (value === null) return null;
  const row = object(value);
  if (row.mode === "fixed") return { mode: "fixed", start: text(row.start), end: text(row.end) };
  if (row.mode === "rolling") return { mode: "rolling", days: integer(row.days) };
  throw new Error("Mash returned an unsupported report period.");
}
export function parseReport(value: unknown): SavedReport {
  const row = object(value);
  const definition = object(row.definition);
  if (definition.refresh !== "manual" && definition.refresh !== "on_open")
    throw new Error("Mash returned an unsupported report refresh setting.");
  return {
    id: text(row.id),
    revision: integer(row.revision),
    created_at: text(row.created_at),
    updated_at: text(row.updated_at),
    needs_refresh: flag(row.needs_refresh),
    result: row.result === null ? null : parseResult(row.result),
    definition: {
      scope: definition.scope === "shared" ? "shared" : "local",
      name: text(definition.name),
      collection: text(definition.collection),
      sql: text(definition.sql),
      parameters: parseParameters(definition.parameters),
      period: period(definition.period),
      time_zone: text(definition.time_zone),
      chart: parseChart(definition.chart),
      show_legend: flag(definition.show_legend),
      refresh: definition.refresh,
    },
  };
}
export async function reportAction(
  action: ReportAction,
  signal: AbortSignal,
  scope: "local" | "shared" = "local",
): Promise<readonly SavedReport[]> {
  const value = object(await insightRequest(`reports?scope=${scope}`, signal, action));
  return list(value.reports).map(parseReport);
}
export const reportListOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "reports"],
  queryFn: ({ signal }) => reportAction({ action: "list" }, signal),
});
