import type { HistorySelection } from "./insightScope";
import { type InsightResult, insightRequest, list, object, parseResult, text } from "./insights";

/** The builder operations used by the dashboard's named Usage views. */
export interface BuilderRequest {
  readonly version: 1;
  readonly nodes?: readonly string[];
  readonly selection?: HistorySelection | null;
  readonly measures: readonly { readonly name: string; readonly alias?: string }[];
  readonly group_by?: readonly (
    | string
    | {
        readonly kind: "time";
        readonly field: string;
        readonly bucket: "day" | "week" | "month";
        readonly timezone: string;
        readonly alias: string;
      }
    | {
        readonly kind: "duration";
        readonly field: string;
        readonly boundaries: readonly number[];
        readonly alias: string;
      }
  )[];
  readonly select?: readonly string[];
  readonly order_by?: readonly { readonly field: string; readonly direction?: "asc" | "desc" }[];
  readonly session?: { readonly idle_minutes: number };
  readonly evidence?: { readonly limit: number; readonly measures: readonly string[] };
}

export interface BuilderResult {
  readonly version: 1;
  readonly result: InsightResult;
  readonly timing_ms: {
    readonly queue: number;
    readonly database: number;
    readonly total: number;
  };
  readonly advice: readonly { readonly code: string; readonly message: string }[];
}

function milliseconds(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value) || value < 0)
    throw new Error("Mash returned an invalid analytical duration.");
  return value;
}

export function parseBuilderResult(value: unknown): BuilderResult {
  const body = object(value);
  if (body.version !== 1) throw new Error("This analytical builder requires a newer dashboard.");
  const timing = object(body.timing_ms);
  return {
    version: 1,
    result: parseResult(body.result),
    timing_ms: {
      queue: milliseconds(timing.queue),
      database: milliseconds(timing.database),
      total: milliseconds(timing.total),
    },
    advice: list(body.advice).map((value) => {
      const advice = object(value);
      return { code: text(advice.code), message: text(advice.message) };
    }),
  };
}

export async function runBuilder(
  request: BuilderRequest,
  signal: AbortSignal,
): Promise<BuilderResult> {
  return parseBuilderResult(await insightRequest("builder/query", signal, { request }));
}
