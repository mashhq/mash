/**
 * The trace's reads of the analytical views.
 *
 * They go to the route the Insights pages use, but through this small reader
 * of their own: an open chat needs a table of rows, not the Insights client
 * and the chart code it brings with it.
 */
import { check } from "./session.svelte";
import { send } from "./transport";

export type Scalar = string | number | boolean | null;

export interface TraceQuery {
  readonly nodes: readonly string[];
  readonly sql: string;
  readonly parameters: Readonly<Record<string, Scalar>>;
  readonly limits: {
    readonly max_rows: number;
    readonly max_bytes: number;
    readonly timeout_ms: number;
  };
}

/** The part of an analytical answer a trace is built from. */
export interface TraceAnswer {
  readonly columns: readonly { readonly name: string }[];
  readonly rows: readonly (readonly Scalar[])[];
  readonly truncated: boolean;
}

function record(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new Error("Mash returned an invalid trace.");
  return value as Record<string, unknown>;
}

function scalar(value: unknown): Scalar {
  if (value === null || ["string", "number", "boolean"].includes(typeof value))
    return value as Scalar;
  throw new Error("Mash returned an invalid trace.");
}

export function parseAnswer(value: unknown): TraceAnswer {
  const answer = record(value);
  if (!Array.isArray(answer.columns) || !Array.isArray(answer.rows))
    throw new Error("Mash returned an invalid trace.");
  const columns = answer.columns.map((column) => {
    const name = record(column).name;
    if (typeof name !== "string") throw new Error("Mash returned an invalid trace.");
    return { name };
  });
  const rows = answer.rows.map((row) => {
    if (!Array.isArray(row) || row.length !== columns.length)
      throw new Error("Mash returned a trace row with mismatched columns.");
    return row.map(scalar);
  });
  return { columns, rows, truncated: answer.truncated === true };
}

export async function readTrace(query: TraceQuery, signal: AbortSignal): Promise<TraceAnswer> {
  const response = await send("/api/insights/query", {
    signal: AbortSignal.any([signal, AbortSignal.timeout(120_000)]),
    cache: "no-store",
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(query),
  });
  if (!response.ok) {
    if (response.status === 401) void check();
    let detail = `The trace could not be read (${response.status}). Check that the dashboard server is available.`;
    try {
      const message = record(record(await response.json()).error).message;
      if (typeof message === "string") detail = message;
    } catch {
      // An intermediary may answer with an empty or HTML body.
    }
    throw new Error(detail);
  }
  return parseAnswer(await response.json());
}
