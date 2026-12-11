import type { ChartSpec } from "./insights";

export interface ChartPoint {
  readonly label: string;
  readonly series: string;
  readonly value: number;
  readonly row: number;
  /** Range bars only: where the bar starts; `value` is where it ends. */
  readonly from?: number;
}

export type ChartKind =
  | "bar"
  | "stacked_bar"
  | "stacked_area"
  | "range_bar"
  | "line"
  | "scatter"
  | "heatmap"
  | "wordcloud"
  | "pie"
  | "donut"
  | "histogram";

export interface ChartSettings {
  readonly kind: ChartKind;
  readonly x: string;
  readonly y: string;
  readonly series: string;
  readonly chart?: ChartSpec;
}

export function chartValues(value: unknown): readonly { label: string; value: string }[] {
  if (!value || typeof value !== "object" || Array.isArray(value)) return [];
  return Object.entries(value)
    .slice(0, 32)
    .flatMap(([label, cell]) => {
      if (cell === null) return [{ label, value: "Unknown" }];
      if (typeof cell === "string" || typeof cell === "boolean")
        return [{ label, value: String(cell) }];
      if (typeof cell === "number" && Number.isFinite(cell))
        return [{ label, value: cell.toLocaleString() }];
      return [];
    });
}

export function chartPoints(
  columns: readonly string[],
  rows: readonly (readonly unknown[])[],
  settings: ChartSettings,
): readonly ChartPoint[] {
  const x = columns.indexOf(settings.x);
  const y = columns.indexOf(settings.y);
  const series = columns.indexOf(settings.series);
  if (x < 0 || y < 0) return [];
  return rows.flatMap((row, index) => {
    const value = row[y];
    if (typeof value !== "number" || !Number.isFinite(value)) return [];
    return [
      {
        label: String(row[x] ?? "Unknown"),
        series: String(row[series] ?? settings.y),
        value,
        row: index,
      },
    ];
  });
}

/** Include zero so bars never exaggerate differences with a truncated axis. */
export function chartDomain(points: readonly ChartPoint[]): { min: number; max: number } {
  const min = Math.min(0, ...points.map((point) => point.value));
  const max = Math.max(0, ...points.map((point) => point.value));
  return { min, max: max === min ? min + 1 : max };
}

export function csv(columns: readonly string[], rows: readonly (readonly unknown[])[]): string {
  const cell = (value: unknown) => `"${String(value ?? "").replaceAll('"', '""')}"`;
  return [columns, ...rows].map((row) => row.map(cell).join(",")).join("\r\n");
}
