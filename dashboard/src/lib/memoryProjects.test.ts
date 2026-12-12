import { expect, it } from "vitest";
import type { InsightResult } from "./insights";
import { savedChart } from "./memoryInsights";
import { memoryData } from "./memoryRows";

it("groups memory under a resolved project without merging namesakes", () => {
  const records: InsightResult = {
    columns: [
      "source_id",
      "node_id",
      "record_id",
      "saved_at",
      "project",
      "project_key",
      "project_name",
    ].map((name) => ({ name, type: "TEXT" })),
    rows: [
      ["s", "node", "a", 1000, "old/repo", "new/repo", "Research"],
      ["s", "node", "b", 1000, "new/repo", "new/repo", "Research"],
      ["s", "node", "c", 1000, "other/repo", "other/repo", "Research"],
    ],
    truncated: false,
    warnings: [],
    visualization: null,
    provenance: { source_revision: "", sources: [], sql: "", parameters: {}, executed_at: "" },
  };
  const data = memoryData({ records, reads: null, confirmations: null, misses: null });
  const chart = savedChart(data.records, "project", "UTC");
  expect(chart.points.map((point) => [point.series, point.value])).toEqual([
    ["Research (new/repo)", 2],
    ["Research (other/repo)", 1],
  ]);
});
