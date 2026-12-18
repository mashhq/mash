import { describe, expect, it } from "vitest";
import { chartResult, detailResult, readScope } from "./activity";

describe("MCP Insights activity", () => {
  const start = Date.parse("2026-01-01T10:00:00Z");
  const end = Date.parse("2026-01-03T08:00:00Z");
  const scope = readScope({ start, end, nodes: ["laptop"] });
  const data = {
    columns: [{ name: "chats" }, { name: "day" }],
    rows: [
      [3, "2026-01-01"],
      [7, "2026-01-03"],
    ],
    visualization: { type: "bar", x: "day", y: "chats" },
    warnings: [],
    truncated: false,
  };

  it("uses the chart hint to preserve row identity and show gaps in a complete range", () => {
    const chart = chartResult({ structuredContent: data }, scope);
    expect(chart.points).toEqual([
      { label: "2026-01-01", value: 3, series: "chats", row: 0 },
      { label: "2026-01-03", value: 7, series: "chats", row: 1 },
    ]);
    expect(chart.categories).toEqual(["2026-01-01", "2026-01-02", "2026-01-03"]);
    const partial = chartResult({ structuredContent: { ...data, truncated: true } }, scope);
    expect(partial.categories).toEqual([]);
    expect(partial.warnings).toEqual(["Mash returned a partial result."]);
  });

  it("refuses out-of-scope dates and malformed drill-down rows", () => {
    expect(() =>
      chartResult({ structuredContent: { ...data, rows: [[7, "2026-01-04"]] } }, scope),
    ).toThrow("unexpected chart values");
    const columns = ["title", "agent", "id", "node"].map((name) => ({ name }));
    expect(() =>
      detailResult({
        structuredContent: { ...data, columns, rows: [["Chat", "codex", 12, "laptop"]] },
      }),
    ).toThrow("unexpected chat details");
  });
});
