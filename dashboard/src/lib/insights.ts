import { queryOptions } from "@tanstack/svelte-query";
import { MashError } from "./api";
import { type FieldCoverage, parseCoverage } from "./coverage";
import type { ChartKind } from "./insightChart";
import { type HistorySelection, parseHistorySelection } from "./insightScope";
import { stableRead } from "./queries";
import type { Wire } from "./routes";
import { check } from "./session.svelte";
import { send } from "./transport";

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
  readonly type: ChartKind;
  readonly x: string;
  readonly x_end?: string | null;
  readonly y?: string | null;
  readonly color?: string | null;
  readonly title?: string | null;
  readonly layout?: "regions" | null;
  readonly color_domain?: readonly string[] | null;
  readonly facet?: string | null;
  readonly orientation?: "vertical" | "horizontal";
  readonly tooltip?: readonly string[] | null;
  readonly bins?: readonly number[] | null;
  readonly overflow?: boolean;
  readonly normalize?: "within_color" | null;
  readonly x_title?: string | null;
  readonly y_title?: string | null;
}
export interface InsightQuery {
  readonly nodes?: readonly string[];
  readonly selection?: HistorySelection | null;
  readonly sql: string;
  readonly parameters: Readonly<Record<string, Scalar>>;
  readonly chart?: ChartSpec | null;
  /** Bounds for this read; the service's own when absent. */
  readonly limits?: {
    readonly max_rows: number;
    readonly max_bytes: number;
    readonly timeout_ms: number;
  };
}
export interface InsightResult {
  readonly columns: readonly { readonly name: string; readonly type: string }[];
  readonly rows: readonly (readonly Scalar[])[];
  readonly truncated: boolean;
  readonly warnings: readonly string[];
  readonly visualization: ChartSpec | null;
  readonly provenance: {
    readonly source_revision: string;
    readonly sources: readonly InsightSource[];
    readonly sql: string;
    readonly parameters: Readonly<Record<string, Scalar>>;
    readonly executed_at: string;
    readonly scope?: HistorySelection | null;
    readonly excluded_undated_messages?: number;
    /** Derived fields the result reads, and how many of its chats have them. */
    readonly coverage?: readonly FieldCoverage[];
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
    type !== "wordcloud" &&
    type !== "pie" &&
    type !== "donut" &&
    type !== "histogram"
  )
    throw new Error("Mash returned an unsupported chart type.");
  if (row.layout != null && row.layout !== "regions")
    throw new Error("Mash returned an unsupported chart layout.");
  if (row.orientation != null && row.orientation !== "vertical" && row.orientation !== "horizontal")
    throw new Error("Mash returned an invalid chart orientation.");
  if (row.normalize != null && row.normalize !== "within_color")
    throw new Error("Mash returned an invalid chart normalization.");
  const bins = row.bins == null ? null : list(row.bins).map(number);
  const tooltip = row.tooltip == null ? null : list(row.tooltip).map(text);
  if (type === "histogram") {
    if (
      row.y != null ||
      row.x_end != null ||
      tooltip !== null ||
      !bins ||
      bins.length < 2 ||
      bins.length > 201 ||
      bins.some((edge, index) => index > 0 && edge <= (bins[index - 1] ?? edge))
    )
      throw new Error("Mash returned invalid histogram bins or fields.");
  } else if (row.y == null || bins !== null || row.normalize != null || row.overflow === true) {
    throw new Error("Mash returned invalid chart fields or histogram options.");
  }
  if (tooltip && tooltip.length > 32)
    throw new Error("Mash returned too many chart tooltip fields.");
  if (row.orientation === "horizontal" && type !== "bar" && type !== "stacked_bar")
    throw new Error("Mash returned horizontal orientation for an unsupported chart.");
  return {
    type,
    x: text(row.x),
    ...(row.x_end == null ? {} : { x_end: text(row.x_end) }),
    y: row.y == null ? null : text(row.y),
    color: row.color == null ? null : text(row.color),
    title: row.title == null ? null : text(row.title),
    ...(row.layout == null ? {} : { layout: "regions" as const }),
    ...(row.color_domain === undefined
      ? {}
      : { color_domain: row.color_domain === null ? null : list(row.color_domain).map(text) }),
    ...(row.facet === undefined ? {} : { facet: row.facet === null ? null : text(row.facet) }),
    ...(row.orientation == null ? {} : { orientation: row.orientation }),
    ...(row.tooltip === undefined ? {} : { tooltip }),
    ...(row.bins === undefined ? {} : { bins }),
    ...(row.overflow === undefined ? {} : { overflow: boolean(row.overflow) }),
    ...(row.normalize === undefined
      ? {}
      : { normalize: row.normalize === null ? null : ("within_color" as const) }),
    ...(row.x_title === undefined
      ? {}
      : { x_title: row.x_title === null ? null : text(row.x_title) }),
    ...(row.y_title === undefined
      ? {}
      : { y_title: row.y_title === null ? null : text(row.y_title) }),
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
  const excludedUndated = provenance.excluded_undated_messages;
  if (
    excludedUndated !== undefined &&
    (typeof excludedUndated !== "number" ||
      !Number.isSafeInteger(excludedUndated) ||
      excludedUndated < 0)
  )
    throw new Error("Mash returned an invalid undated-message count.");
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
    provenance: {
      source_revision: text(provenance.source_revision),
      sources: list(provenance.sources).map(parseSource),
      sql: text(provenance.sql),
      parameters: parseParameters(provenance.parameters),
      executed_at: text(provenance.executed_at),
      ...(provenance.scope === undefined ? {} : { scope: parseHistorySelection(provenance.scope) }),
      ...(excludedUndated === undefined ? {} : { excluded_undated_messages: excludedUndated }),
      ...(provenance.coverage === undefined
        ? {}
        : { coverage: parseCoverage(provenance.coverage) }),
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
  timeoutMs = 120_000,
): Promise<unknown> {
  return (await insightResponse(path, signal, body, method, timeoutMs)).json();
}

/** Shared transport and typed HTTP failures for JSON and streamed answers. */
export async function insightResponse(
  path: string,
  signal: AbortSignal,
  body?: unknown,
  method = "POST",
  timeoutMs = 120_000,
): Promise<Response> {
  const response = await send(`/api/insights/${path}`, {
    signal: AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)]),
    cache: "no-store",
    ...(body === undefined
      ? {}
      : { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }),
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `Insights request failed (${response.status}). Check that the dashboard server is available.`;
    let kind: Wire["ErrorKind"] | undefined;
    let recommendedAction: Wire["RecommendedAction"] | undefined;
    let retryable = false;
    try {
      const value: unknown = await response.json();
      const failure = object(object(value).error);
      detail = text(failure.message);
      // The server's typed failures name their kind; the contract lists them.
      if (typeof failure.kind === "string") kind = failure.kind as Wire["ErrorKind"];
      const actions = [
        "init",
        "index",
        "models install",
        "start-qdrant",
        "insights install",
      ] as const;
      recommendedAction = actions.find((action) => action === failure.recommended_action);
      retryable = failure.retryable === true;
    } catch {
      // HTTP intermediaries and middleware may return an empty or HTML body.
    }
    throw kind
      ? new MashError(detail, {
          kind,
          message: detail,
          retryable,
          recommended_action: recommendedAction ?? null,
        })
      : new Error(detail);
  }
  return response;
}
export const insightStatusOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "status"],
  queryFn: async ({ signal }) => {
    const row = object(await insightRequest("status", signal));
    return {
      available: boolean(row.available),
      message: text(row.message),
    };
  },
});
export const insightSchemaOptions = queryOptions({
  ...stableRead,
  queryKey: ["insights", "schema"],
  queryFn: async ({ signal }) => parseSchema(await insightRequest("schema", signal)),
});
/**
 * What a query the reader wrote got wrong, in the service's words, when the
 * failure is the query's own: a mistake in it or its time limit. Running it
 * again unchanged fails the same way, so it is shown as advice on the query,
 * not as a failure to retry.
 */
export function queryMistake(error: unknown): string | undefined {
  return error instanceof MashError && (error.kind === "usage" || error.kind === "query-timeout")
    ? error.detail
    : undefined;
}
export async function runInsight(query: InsightQuery, signal: AbortSignal): Promise<InsightResult> {
  return parseResult(await insightRequest("query", signal, query));
}
