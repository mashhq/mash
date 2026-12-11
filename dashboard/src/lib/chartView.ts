// What the dashboard draws itself from Insights' renderer-neutral chart hint
// (ChartSpec): each kind's rows and colours, worked out here so the
// components only lay them out. Word clouds alone still go through Vega
// (InsightChart) until they are replaced (mashhq/mash#273).
import { agentNamed, agents } from "./agents";
import type { ChartKind, ChartPoint, ChartSettings } from "./insightChart";
import type { ChartSpec, Scalar } from "./insights";

export type NativeKind = Exclude<ChartKind, "wordcloud">;

export function nativeKind(kind: ChartKind): kind is NativeKind {
  return kind !== "wordcloud";
}

/** Bars side by side only where a category holds more than one series. */
export function grouped(points: readonly ChartPoint[]): boolean {
  const seen = new Map<string, string>();
  return points.some((point) => {
    const series = seen.get(point.label);
    seen.set(point.label, point.series);
    return series !== undefined && series !== point.series;
  });
}

/** The categorical palette, in the order Vega-Lite gave series. */
const palette = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
  "var(--chart-7)",
  "var(--chart-8)",
] as const;

export interface SeriesEntry {
  /** A key safe for CSS and LayerChart's accessors; names may hold anything. */
  readonly key: string;
  readonly name: string;
  readonly label: string;
  readonly color: string;
}

/**
 * The series in colour order: those `order` names first, in its order, then
 * the rest ascending, as Vega-Lite's nominal colour scale sorted them. A
 * series named in `order` keeps its colour whether or not the others are
 * present, so a filtered chart colours an agent as the whole one did.
 */
export function seriesEntries(
  points: readonly ChartPoint[],
  order: readonly string[] = [],
  label: (series: string) => string = (series) => series,
): readonly SeriesEntry[] {
  const present = new Set(points.map((point) => point.series));
  const rest = [...present].filter((series) => !order.includes(series)).sort();
  const domain = [...new Set([...order, ...rest])];
  return domain
    .map((name, index) => ({ name, index }))
    .filter(({ name }) => present.has(name))
    .map(({ name, index }, position) => ({
      key: `s${position}`,
      name,
      label: label(name),
      color: palette[index % palette.length] ?? palette[0],
    }));
}

export interface StackedRow {
  readonly label: string;
  /** The source row behind each series' segment, by series key. */
  readonly rows: Readonly<Record<string, number>>;
  readonly [key: string]: unknown;
}

/**
 * One row per category, in the order the categories first appear (the
 * query's order is the chart's), with each series' value under its key.
 * A series missing from a category stacks as nothing there. `categories`
 * names every category to show, in order, including ones without values,
 * such as the days with no prompts on a timeline.
 */
export function stackedRows(
  points: readonly ChartPoint[],
  series: readonly SeriesEntry[],
  categories: readonly string[] = [],
): readonly StackedRow[] {
  const keys = new Map(series.map((entry) => [entry.name, entry.key]));
  type Row = { label: string; rows: Record<string, number> } & Record<string, unknown>;
  const empty = (label: string): Row => ({
    ...Object.fromEntries(series.map((entry) => [entry.key, 0])),
    label,
    rows: {},
  });
  const rows = new Map<string, Row>(categories.map((label) => [label, empty(label)]));
  for (const point of points) {
    const key = keys.get(point.series);
    if (key === undefined) continue;
    const row = rows.get(point.label) ?? empty(point.label);
    row[key] = (Number(row[key]) || 0) + point.value;
    row.rows[key] ??= point.row;
    rows.set(point.label, row);
  }
  return [...rows.values()];
}

/** Numbers and ISO dates ascend; other categories keep the order they first appear in. */
export function categories(values: readonly string[]): readonly string[] {
  const unique = [...new Set(values)];
  if (unique.length > 0 && unique.every((value) => Number.isFinite(Number(value))))
    return unique.toSorted((left, right) => Number(left) - Number(right));
  if (unique.every((value) => /^\d{4}-\d{2}-\d{2}/.test(value))) return unique.toSorted();
  return unique;
}

export interface HeatmapGrid {
  readonly columns: readonly string[];
  readonly rows: readonly string[];
  readonly cells: readonly ChartPoint[];
  /** Places with no row, drawn as the empty grid rather than left out. */
  readonly gaps: readonly { readonly label: string; readonly series: string }[];
  readonly max: number;
}

/** A heatmap's cells at x (label) and y (series), shaded by value. */
export function heatmapGrid(points: readonly ChartPoint[]): HeatmapGrid {
  const columns = categories(points.map((point) => point.label));
  const rows = categories(points.map((point) => point.series));
  const filled = new Set(points.map((point) => JSON.stringify([point.label, point.series])));
  return {
    columns,
    rows,
    cells: points,
    gaps: rows.flatMap((series) =>
      columns
        .filter((label) => !filled.has(JSON.stringify([label, series])))
        .map((label) => ({ label, series })),
    ),
    max: Math.max(0, ...points.map((point) => point.value)),
  };
}

/** Agent IDs read as the agents' names, as the Vega-Lite charts labelled them. */
export function displayName(value: string): string {
  const agent = agentNamed(value);
  return agent ? agents[agent].name : value;
}

/** A cell's colour: the empty grid's surface at zero, the first chart colour at the most. */
export function heatmapShade(value: number, max: number): string {
  const share = max > 0 ? Math.max(0, Math.min(1, value / max)) : 0;
  return `color-mix(in srgb, var(--chart-1) ${Math.round(share * 100)}%, var(--surface-muted))`;
}

/**
 * The dashboard's chart settings for a hint. A heatmap names its vertical
 * category in `y` and its value in `color`; the settings name the value `y`
 * and the category `series`, as every other kind does.
 */
export function settingsFromSpec(
  spec: ChartSpec | null,
  columns: readonly { readonly name: string }[],
  rows: readonly (readonly Scalar[])[],
): Omit<ChartSettings, "chart"> {
  const numeric = columns.find((_, index) => rows.some((row) => typeof row[index] === "number"));
  const kind = spec?.type ?? "bar";
  const x = spec?.x ?? columns[0]?.name ?? "";
  if (spec?.type === "heatmap") return { kind, x, y: spec.color ?? "", series: spec.y ?? "" };
  // Horizontal bars put the category in y and the value in x.
  if ((spec?.type === "bar" || spec?.type === "stacked_bar") && spec.orientation === "horizontal")
    return { kind, x: spec.y ?? "", y: spec.x, series: spec.color ?? "" };
  const y = spec?.type === "histogram" ? "" : (spec?.y ?? numeric?.name ?? "");
  return { kind, x, y, series: spec?.color ?? "" };
}

/** A hint's value and category axis titles, whichever way its bars run. */
export function axisTitles(spec: ChartSpec | null): { value: string; category: string } {
  const horizontal = spec?.orientation === "horizontal";
  const [x, y] = [spec?.x_title ?? "", spec?.y_title ?? ""];
  return horizontal ? { value: x, category: y } : { value: y, category: x };
}

/** The hint for chart settings, the inverse of settingsFromSpec. */
export function specFromSettings(settings: ChartSettings, title: string): ChartSpec {
  if (settings.chart) return settings.chart;
  const heatmap = settings.kind === "heatmap";
  return {
    type: settings.kind,
    x: settings.x,
    y: heatmap ? settings.series : settings.y,
    color: (heatmap ? settings.y : settings.series) || null,
    title,
  };
}
