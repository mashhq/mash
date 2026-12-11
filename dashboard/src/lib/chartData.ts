// The rows behind the chart kinds whose marks are not one row each: a
// histogram's bins and a range bar's spans, worked out from the result's own
// rows and its chart hint, as the Python runtime does for its own drawings.
import { type ChartPoint, chartValues } from "./insightChart";
import type { ChartSpec, Scalar } from "./insights";

export interface ChartDetail {
  readonly label: string;
  readonly value: string;
}

/** A row's values by column name, limited to `fields` when the hint names them. */
export function rowDetails(
  columns: readonly string[],
  row: readonly Scalar[] | undefined,
  fields?: readonly string[] | null,
): readonly ChartDetail[] {
  if (!row) return [];
  const names = fields?.length ? fields : columns;
  return chartValues(
    Object.fromEntries(
      names.flatMap((name) => {
        const index = columns.indexOf(name);
        return index < 0 ? [] : [[name.replaceAll("_", " "), row[index] ?? null]];
      }),
    ),
  );
}

/** Python's shortest round-trip number, so bins are named as the runtime names them. */
function edge(value: number): string {
  return String(value);
}

export interface Histogram {
  readonly points: readonly ChartPoint[];
  readonly details: ReadonlyMap<number, readonly ChartDetail[]>;
}

/**
 * A histogram's counts per bin and colour group: `bins` are increasing edges,
 * the last bin closed; overflow adds a bin either side. With `normalize` each
 * value is its share of the group's observations.
 */
export function histogramPoints(
  columns: readonly string[],
  rows: readonly (readonly Scalar[])[],
  spec: ChartSpec,
): Histogram {
  const edges = spec.bins ?? [];
  if (edges.length < 2) return { points: [], details: new Map() };
  const bins = edges
    .slice(0, -1)
    .map(
      (left, index) =>
        `[${edge(left)}, ${edge(edges[index + 1] ?? left)}${index === edges.length - 2 ? "]" : ")"}`,
    );
  const labels = spec.overflow
    ? [`< ${edge(edges[0] ?? 0)}`, ...bins, `> ${edge(edges.at(-1) ?? 0)}`]
    : bins;
  const x = columns.indexOf(spec.x);
  const color = spec.color ? columns.indexOf(spec.color) : -1;
  const groups = new Map<string, { counts: number[]; missing: number }>();
  for (const row of rows) {
    const name = color < 0 ? "Count" : String(row[color] ?? "Unknown");
    const group = groups.get(name) ?? { counts: labels.map(() => 0), missing: 0 };
    groups.set(name, group);
    const value = row[x];
    if (typeof value !== "number" || !Number.isFinite(value)) {
      group.missing += 1;
      continue;
    }
    const first = edges[0] ?? 0;
    const last = edges.at(-1) ?? 0;
    if (!spec.overflow && (value < first || value > last)) continue;
    const index =
      value < first
        ? 0
        : value > last
          ? labels.length - 1
          : Math.min(
              edges.findLastIndex((bound) => bound <= value),
              edges.length - 2,
            ) + (spec.overflow ? 1 : 0);
    group.counts[index] = (group.counts[index] ?? 0) + 1;
  }
  const share = spec.normalize === "within_color";
  const title = spec.x_title ?? spec.x.replaceAll("_", " ");
  const points: ChartPoint[] = [];
  const details = new Map<number, readonly ChartDetail[]>();
  for (const [series, group] of groups) {
    const total = group.counts.reduce((sum, count) => sum + count, 0);
    for (const [index, label] of labels.entries()) {
      const count = group.counts[index] ?? 0;
      const row = points.length;
      points.push({ label, series, value: share ? (total ? count / total : 0) : count, row });
      details.set(row, [
        ...(color < 0 ? [] : [{ label: (spec.color ?? "").replaceAll("_", " "), value: series }]),
        { label: title, value: label },
        { label: "Count", value: count.toLocaleString() },
        { label: "Group observations", value: total.toLocaleString() },
        {
          label: "Share within group",
          value: (total ? count / total : 0).toLocaleString(undefined, {
            style: "percent",
            maximumFractionDigits: 1,
          }),
        },
        { label: "Missing observations", value: group.missing.toLocaleString() },
      ]);
    }
  }
  return { points, details };
}

/** A position as a number: dates as their time, numbers as themselves. */
function position(value: Scalar | undefined): { at: number; date: boolean } | null {
  if (typeof value === "number" && Number.isFinite(value)) return { at: value, date: false };
  if (typeof value !== "string") return null;
  const at = Date.parse(/^\d{4}-\d{2}-\d{2}$/.test(value) ? `${value}T00:00:00Z` : value);
  return Number.isFinite(at) ? { at, date: true } : null;
}

export interface Ranges {
  readonly points: readonly ChartPoint[];
  /** Positions are times, drawn on a calendar axis. */
  readonly time: boolean;
  /** A display name for each category, where the rows carry one. */
  readonly names: ReadonlyMap<string, string>;
}

/** Range bars: one bar per row from x to x_end, in the row's y category. */
export function rangePoints(
  columns: readonly string[],
  rows: readonly (readonly Scalar[])[],
  spec: ChartSpec,
): Ranges {
  const [start, end, category] = [spec.x, spec.x_end ?? "", spec.y ?? ""].map((name) =>
    columns.indexOf(name),
  );
  const color = spec.color ? columns.indexOf(spec.color) : -1;
  // Project phases name each topic beside its ID.
  const named = spec.y === "topic_id" ? columns.indexOf("topic_label") : -1;
  const names = new Map<string, string>();
  let time = false;
  const points = rows.flatMap((row, index): ChartPoint[] => {
    const [from, to] = [position(row[start ?? -1]), position(row[end ?? -1])];
    if (!from || !to) return [];
    time ||= from.date;
    const label = String(row[category ?? -1] ?? "Unknown");
    if (named >= 0 && typeof row[named] === "string") names.set(label, String(row[named]));
    return [
      {
        label,
        series: color < 0 ? label : String(row[color] ?? "Unknown"),
        value: to.at,
        from: from.at,
        row: index,
      },
    ];
  });
  return { points, time, names };
}
