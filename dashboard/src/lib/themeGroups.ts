import type { ThemeChart } from "./themeTypes";

/** Older saved results can use the same measured map rows in a faceted view. */
export function groupedChart(map: ThemeChart | undefined): ThemeChart | undefined {
  if (!map?.vega_lite) return undefined;
  const { mark, encoding, ...root } = map.vega_lite;
  if (!mark || !encoding || !map.columns.some((column) => column.name === "cluster_id"))
    return undefined;
  return {
    ...map,
    visualization: map.visualization
      ? { ...map.visualization, title: "Related chat groups" }
      : null,
    vega_lite: {
      ...root,
      facet: { field: "cluster_id", type: "nominal", header: { title: null } },
      columns: 2,
      resolve: { scale: { x: "independent", y: "independent" } },
      spec: { mark, encoding },
    },
  };
}

export function chartRows(chart: ThemeChart | undefined): readonly Record<string, unknown>[] {
  const data = chart?.vega_lite?.data;
  if (!data || typeof data !== "object" || !("values" in data) || !Array.isArray(data.values))
    return [];
  return data.values.filter((row): row is Record<string, unknown> =>
    Boolean(row && typeof row === "object" && !Array.isArray(row)),
  );
}
