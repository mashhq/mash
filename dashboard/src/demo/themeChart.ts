import type { ChartSpec, Scalar } from "../lib/insights";

export function themeChartFixture(
  names: string[],
  rows: Scalar[][],
  visualization: ChartSpec,
  provenance: Record<string, unknown>,
): Record<string, unknown> {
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
  };
}
