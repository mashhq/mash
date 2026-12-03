import type { VegaChartSpec } from "./vegaChart";

/** Illustrations explain the two views before a person runs an analysis. */
export function themeIllustration(kind: "topics" | "clusters"): VegaChartSpec {
  const values = Array.from({ length: 6 }, (_, group) =>
    Array.from({ length: 25 }, (_, step) => ({
      group: String(group),
      x:
        kind === "topics"
          ? step
          : (group % 3) * 4 + Math.sin(step * 1.7 + group) * (0.5 + step / 40),
      y:
        kind === "topics"
          ? 5 + Math.sin(step / 3 + group * 0.6) * 3 + Math.cos(step / 2 + group)
          : Math.floor(group / 3) * 4 + Math.cos(step * 1.1 + group) * (0.5 + step / 40),
    })),
  ).flat();
  return {
    $schema: "https://vega.github.io/schema/vega-lite/v5.json",
    data: { values },
    mark:
      kind === "topics"
        ? { type: "area", interpolate: "monotone", opacity: 0.75 }
        : { type: "point", filled: true, size: 30, opacity: 0.8 },
    encoding: {
      x: { field: "x", type: "quantitative", axis: null },
      y: { field: "y", type: "quantitative", axis: null, stack: kind === "topics" ? "zero" : null },
      color: { field: "group", type: "nominal", legend: null },
    },
  };
}
