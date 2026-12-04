import { themeFixture } from "../demo/themes";
import { list, object } from "../lib/insights";
import { defaultThemeOptions } from "../lib/themeScope";

/** Two equally populated groups whose measured spans differ by a factor of ten. */
export function clusterSpreadFixture(now: number): Record<string, unknown> {
  const result = themeFixture({ ...defaultThemeOptions("clusters"), selection: {} }, now);
  const clusters = list(result.clusters).slice(0, 2).map(object);
  const membership = list(result.membership).map(object);
  const charts = object(result.charts);
  const map = object(charts.map);
  const rows = clusters.flatMap((cluster, index) => {
    const members = list(map.rows)
      .map(list)
      .filter((row) => row[2] === cluster.id)
      .slice(0, 4);
    return members.map((row, position) => [
      position * (index === 0 ? 1 : 10),
      position * (index === 0 ? 1 : 10),
      ...row.slice(2),
    ]);
  });
  const spec = object(map.vega_lite);
  const { mark, encoding, ...root } = spec;
  return {
    ...result,
    coverage: {
      ...object(result.coverage),
      selected_units: rows.length,
      eligible_units: rows.length,
      attempted_units: rows.length,
      analysed_units: rows.length,
    },
    clusters: clusters.map((cluster, index) => ({
      ...cluster,
      label: index === 0 ? "Release planning" : "Search improvements",
      unit_count: 4,
    })),
    membership: rows.map((row) => ({
      ...membership.find((member) => object(member.ref).chat_id === row[5]),
      x: row[0],
      y: row[1],
    })),
    charts: {
      map: { ...map, rows },
      groups: {
        ...map,
        rows,
        vega_lite: {
          ...root,
          facet: { field: "cluster_id", type: "nominal" },
          resolve: { scale: { x: "independent", y: "independent" } },
          spec: { mark, encoding },
        },
      },
    },
  };
}
