import type { ChartSpec, Scalar } from "../lib/insights";

export function themeChartFixture(
  names: string[],
  rows: Scalar[][],
  visualization: ChartSpec,
  provenance: Record<string, unknown>,
  groups: readonly { readonly label: string }[],
): Record<string, unknown> {
  const values = rows.map((row, __mash_row) => ({
    ...Object.fromEntries(names.map((name, index) => [name, row[index]])),
    __mash_row,
  }));
  return {
    columns: names.map((name, index) => ({
      name,
      type: typeof rows[0]?.[index] === "number" ? "DOUBLE" : "VARCHAR",
    })),
    rows,
    visualization,
    warnings: [],
    truncated: false,
    provenance,
    vega_lite: {
      $schema: "https://vega.github.io/schema/vega-lite/v5.json",
      data: { values },
      mark: {
        type:
          visualization.type === "stacked_area"
            ? "area"
            : visualization.type === "scatter"
              ? "point"
              : visualization.type === "line"
                ? "line"
                : "bar",
        tooltip: true,
        filled: true,
        ...(visualization.type === "scatter" ? { size: 64, opacity: 0.8 } : {}),
      },
      encoding: {
        x: {
          field: visualization.x,
          type:
            visualization.type === "scatter"
              ? "quantitative"
              : visualization.type === "stacked_area" || visualization.type === "line"
                ? "temporal"
                : "nominal",
          title: null,
          ...(visualization.type === "scatter" ? { axis: null } : {}),
        },
        y: {
          field: visualization.y,
          type: "quantitative",
          title: null,
          ...(visualization.type === "scatter" ? { axis: null } : {}),
        },
        ...(visualization.color
          ? {
              color: {
                field: visualization.color,
                type: "nominal",
                title: null,
                sort: null,
                scale: { domain: groups.map((group) => group.label) },
              },
            }
          : {}),
      },
    },
  };
}
