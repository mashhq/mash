export interface ChartPoint {
  readonly label: string;
  readonly series: string;
  readonly value: number;
  readonly row: number;
}

export type ChartKind =
  | "bar"
  | "stacked_bar"
  | "stacked_area"
  | "range_bar"
  | "line"
  | "scatter"
  | "heatmap"
  | "wordcloud";

export interface ChartSettings {
  readonly kind: ChartKind;
  readonly x: string;
  readonly y: string;
  readonly series: string;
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
