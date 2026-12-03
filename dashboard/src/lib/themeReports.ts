import { insightRequest, list, object, parseParameters, type Scalar, text } from "./insights";
import { parseThemePresentation, type ThemePresentation } from "./themeControls";
import {
  numeric,
  parseThemeOptions,
  parseThemeResult,
  type ThemeOptions,
  type ThemeResult,
} from "./themes";

function flag(value: unknown): boolean {
  if (typeof value !== "boolean") throw new Error("Mash returned an invalid saved view flag.");
  return value;
}

export interface ThemeDefinition {
  readonly analysis_presentation?: ThemePresentation;
  readonly name: string;
  readonly collection: string;
  readonly scope: "local" | "shared";
  readonly analysis: ThemeOptions;
  readonly sql: null;
  readonly parameters: Readonly<Record<string, Scalar>>;
  readonly period:
    | { readonly mode: "rolling"; readonly days: number }
    | { readonly mode: "fixed"; readonly start: string; readonly end: string }
    | null;
  readonly time_zone: string;
  readonly chart: null;
  readonly show_legend: boolean;
  readonly refresh: "manual" | "on_open";
}
export interface SavedTheme {
  readonly id: string;
  readonly revision: number;
  readonly updated_at: string;
  readonly definition: ThemeDefinition;
  readonly result: ThemeResult | null;
  readonly needs_refresh: boolean;
}
function parseSavedTheme(value: unknown): SavedTheme {
  const row = object(value);
  const definition = object(row.definition);
  const period = definition.period == null ? null : object(definition.period);
  return {
    id: text(row.id),
    revision: numeric(row.revision),
    updated_at: text(row.updated_at),
    needs_refresh: flag(row.needs_refresh),
    result: row.result == null ? null : parseThemeResult(row.result),
    definition: {
      analysis_presentation: parseThemePresentation(definition.analysis_presentation),
      name: text(definition.name),
      collection: text(definition.collection),
      scope: definition.scope === "shared" ? "shared" : "local",
      analysis: parseThemeOptions(definition.analysis),
      sql: null,
      parameters: parseParameters(definition.parameters),
      period:
        period == null
          ? null
          : period.mode === "rolling"
            ? { mode: "rolling", days: numeric(period.days) }
            : { mode: "fixed", start: text(period.start), end: text(period.end) },
      time_zone: text(definition.time_zone),
      chart: null,
      show_legend: flag(definition.show_legend),
      refresh: definition.refresh === "on_open" ? "on_open" : "manual",
    },
  };
}
export async function themeReportAction(
  scope: "local" | "shared",
  action:
    | { readonly action: "list" }
    | { readonly action: "get"; readonly id: string }
    | {
        readonly action: "delete" | "refresh";
        readonly id: string;
        readonly expected_revision: number;
      }
    | { readonly action: "save"; readonly definition: ThemeDefinition },
  signal: AbortSignal,
): Promise<readonly SavedTheme[]> {
  const response = object(await insightRequest(`reports?scope=${scope}`, signal, action));
  return list(response.reports)
    .filter((value) => object(object(value).definition).analysis != null)
    .map(parseSavedTheme);
}
