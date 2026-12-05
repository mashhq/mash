import { queryOptions } from "@tanstack/svelte-query";
import { parseSnapshotScope, type SnapshotScope } from "./insightScope";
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
  readonly selection?: SnapshotScope | null;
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

export function previousPeriodParameters(
  parameters: Readonly<Record<string, Scalar>>,
  period: ReportPeriod | null,
  timeZone: string,
): Readonly<Record<string, Scalar>> {
  const from = new Date(String(parameters.from)).getTime();
  const to = new Date(String(parameters.to)).getTime();
  if (!Number.isFinite(from) || !Number.isFinite(to) || to <= from)
    throw new Error("This query needs valid $from and $to date parameters to compare periods.");
  if (!period)
    return {
      ...parameters,
      from: new Date(from - (to - from)).toISOString(),
      to: new Date(from).toISOString(),
    };
  const days =
    period.mode === "rolling"
      ? period.days
      : parseDate(period.end).compare(parseDate(period.start));
  const start = parseAbsolute(new Date(from).toISOString(), timeZone);
  return {
    ...parameters,
    from: start.subtract({ days }).toAbsoluteString(),
    to: start.toAbsoluteString(),
  };
}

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
      ...(definition.selection === undefined
        ? {}
        : { selection: parseSnapshotScope(definition.selection) }),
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
  return list(value.reports)
    .filter((value) => object(object(value).definition).analysis == null)
    .map(parseReport);
}
export const reportListOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "reports"],
  queryFn: ({ signal }) => reportAction({ action: "list" }, signal),
});

import { parseAbsolute, parseDate } from "@internationalized/date";
