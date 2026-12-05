import { queryOptions } from "@tanstack/svelte-query";
import { stableRead } from "./queries";
import { check } from "./session.svelte";
import { send } from "./transport";
import { parseVegaChart, type VegaChartSpec } from "./vegaChart";

export type Scalar = string | number | boolean | null;
interface InsightSource {
  readonly id: string;
  readonly node: string;
  readonly revision: number;
  readonly record_revision: string;
  readonly schema_version: number;
  readonly coverage: "complete" | "partial" | "unknown";
}
export interface ChartSpec {
  readonly type:
    | "bar"
    | "line"
    | "scatter"
    | "heatmap"
    | "stacked_bar"
    | "stacked_area"
    | "range_bar"
    | "wordcloud";
  readonly x: string;
  readonly x_end?: string | null;
  readonly y: string;
  readonly color?: string | null;
  readonly title?: string | null;
  readonly layout?: "regions" | null;
}
export interface InsightQuery {
  readonly scope?: "local" | "shared";
  readonly sql: string;
  readonly parameters: Readonly<Record<string, Scalar>>;
  readonly chart?: ChartSpec | null;
}
export interface InsightResult {
  readonly columns: readonly { readonly name: string; readonly type: string }[];
  readonly rows: readonly (readonly Scalar[])[];
  readonly truncated: boolean;
  readonly warnings: readonly string[];
  readonly visualization: ChartSpec | null;
  readonly vega_lite?: VegaChartSpec | null;
  readonly vega?: VegaChartSpec | null;
  readonly provenance: {
    readonly snapshot_id: string;
    readonly sources: readonly InsightSource[];
    readonly sql: string;
    readonly parameters: Readonly<Record<string, Scalar>>;
    readonly executed_at: string;
  };
}
export interface InsightTable {
  readonly name: string;
  readonly description: string;
  readonly columns: readonly {
    readonly name: string;
    readonly type: string;
    readonly description: string;
  }[];
}

export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("Mash returned an invalid analytical response.");
  return value as Record<string, unknown>;
}
export function text(value: unknown): string {
  if (typeof value !== "string") throw new Error("Mash returned an invalid analytical text field.");
  return value;
}
export function list(value: unknown): readonly unknown[] {
  if (!Array.isArray(value)) throw new Error("Mash returned an invalid analytical list.");
  return value;
}
function number(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value))
    throw new Error("Mash returned an invalid analytical number.");
  return value;
}
function boolean(value: unknown): boolean {
  if (typeof value !== "boolean") throw new Error("Mash returned an invalid analytical flag.");
  return value;
}
function scalar(value: unknown): Scalar {
  if (value === null || typeof value === "string" || typeof value === "boolean") return value;
  return number(value);
}
export function parseParameters(value: unknown): Readonly<Record<string, Scalar>> {
  return Object.fromEntries(
    Object.entries(object(value)).map(([key, item]) => [key, scalar(item)]),
  );
}
export function parseChart(value: unknown): ChartSpec | null {
  if (value === null || value === undefined) return null;
  const row = object(value);
  const type = row.type;
  if (
    type !== "bar" &&
    type !== "line" &&
    type !== "scatter" &&
    type !== "heatmap" &&
    type !== "stacked_bar" &&
    type !== "stacked_area" &&
    type !== "range_bar" &&
    type !== "wordcloud"
  )
    throw new Error("Mash returned an unsupported chart type.");
  if (row.layout != null && row.layout !== "regions")
    throw new Error("Mash returned an unsupported chart layout.");
  return {
    type,
    x: text(row.x),
    ...(row.x_end == null ? {} : { x_end: text(row.x_end) }),
    y: text(row.y),
    color: row.color == null ? null : text(row.color),
    title: row.title == null ? null : text(row.title),
    ...(row.layout == null ? {} : { layout: "regions" as const }),
  };
}
function parseSource(value: unknown): InsightSource {
  const row = object(value);
  const coverage = row.coverage;
  if (coverage !== "complete" && coverage !== "partial" && coverage !== "unknown")
    throw new Error("Mash returned an invalid source coverage.");
  return {
    id: text(row.id),
    node: text(row.node),
    revision: number(row.revision),
    record_revision: text(row.record_revision),
    schema_version: number(row.schema_version),
    coverage,
  };
}
export function parseResult(value: unknown): InsightResult {
  const row = object(value);
  const provenance = object(row.provenance);
  const columns = list(row.columns).map((value) => {
    const column = object(value);
    return { name: text(column.name), type: text(column.type) };
  });
  const rows = list(row.rows).map((value) => {
    const cells = list(value).map(scalar);
    if (cells.length !== columns.length)
      throw new Error("Mash returned an analytical row with mismatched columns.");
    return cells;
  });
  return {
    columns,
    rows,
    truncated: boolean(row.truncated),
    warnings: list(row.warnings).map(text),
    visualization: parseChart(row.visualization),
    ...(row.vega_lite === undefined ? {} : { vega_lite: parseVegaChart(row.vega_lite) }),
    ...(row.vega === undefined ? {} : { vega: parseVegaChart(row.vega) }),
    provenance: {
      snapshot_id: text(provenance.snapshot_id),
      sources: list(provenance.sources).map(parseSource),
      sql: text(provenance.sql),
      parameters: parseParameters(provenance.parameters),
      executed_at: text(provenance.executed_at),
    },
  };
}
function parseSchema(value: unknown): readonly InsightTable[] {
  const body = object(value);
  if (body.format_version !== 1)
    throw new Error("This analytical schema requires a newer dashboard.");
  return list(body.tables).map((value) => {
    const row = object(value);
    return {
      name: text(row.name),
      description: text(row.description),
      columns: list(row.columns).map((value) => {
        const column = object(value);
        return {
          name: text(column.name),
          type: text(column.type),
          description: column.description === undefined ? "" : text(column.description),
        };
      }),
    };
  });
}

export async function insightRequest(
  path: string,
  signal: AbortSignal,
  body?: unknown,
  method = "POST",
): Promise<unknown> {
  const response = await send(`/api/insights/${path}`, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(120_000)]),
    cache: "no-store",
    ...(body === undefined
      ? {}
      : { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }),
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `Insights request failed (${response.status}). Check that the dashboard server is available.`;
    try {
      const value: unknown = await response.json();
      detail = text(object(object(value).error).message);
    } catch {
      // HTTP intermediaries and middleware may return an empty or HTML body.
    }
    throw new Error(detail);
  }
  return response.json();
}
export const insightStatusOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "status"],
  queryFn: async ({ signal }) => {
    const row = object(await insightRequest("status", signal));
    const defaultScope: "shared" | "local" = row.default_scope === "shared" ? "shared" : "local";
    return {
      available: boolean(row.available),
      message: text(row.message),
      defaultScope,
      sharedAvailable: row.shared_available === true,
    };
  },
});
export const insightSchemaOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "schema"],
  queryFn: async ({ signal }) => parseSchema(await insightRequest("schema", signal)),
});
export async function runInsight(query: InsightQuery, signal: AbortSignal): Promise<InsightResult> {
  return parseResult(await insightRequest("query", signal, query));
}
