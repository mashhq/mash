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

export function chartRows(chart: ThemeChart | undefined): readonly Record<string, unknown>[] {
  const nativeData = chart?.vega?.data;
  const data = Array.isArray(nativeData)
    ? nativeData.find((source) => source?.name === "rows")
    : chart?.vega_lite?.data;
  if (!data || typeof data !== "object" || !("values" in data) || !Array.isArray(data.values))
    return [];
  return data.values.filter((row: unknown): row is Record<string, unknown> =>
    Boolean(row && typeof row === "object" && !Array.isArray(row)),
  );
}
