import type { ThemeChart } from "./themeTypes";

/** Old saved maps supply the same canonical rows for the membership layout. */
export function groupedChart(map: ThemeChart | undefined): ThemeChart | undefined {
  if (!map?.columns.some((column) => column.name === "cluster_id")) return undefined;
  return {
    ...map,
    visualization: map.visualization
      ? { ...map.visualization, title: "Related chat groups", layout: "regions" }
      : null,
  };
}

/** A chart's rows by column name, each with its identity as `__mash_row`. */
export function chartRows(chart: ThemeChart | undefined): readonly Record<string, unknown>[] {
  if (!chart) return [];
  return chart.rows.map((row, index) => ({
    ...Object.fromEntries(chart.columns.map((column, at) => [column.name, row[at] ?? null])),
    __mash_row: chart.row_ids?.[index] ?? index,
  }));
}
