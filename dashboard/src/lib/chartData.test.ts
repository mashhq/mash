import { describe, expect, it } from "vitest";
import { histogramPoints, rangePoints, rowDetails } from "./chartData";
import type { ChartSpec } from "./insights";

describe("histogram bins", () => {
  const columns = ["agent", "minutes"];
  const rows = [
    ["codex", 1],
    ["codex", 5],
    ["codex", 15],
    ["codex", null],
    ["claude-code", 20],
    ["claude-code", -1],
  ];
  const spec: ChartSpec = {
    type: "histogram",
    x: "minutes",
    color: "agent",
    bins: [0, 5, 15],
    overflow: true,
  };

  it("counts each group per bin, closing the last bin and adding overflow either side", () => {
    const { points } = histogramPoints(columns, rows, spec);
    expect(points.map((point) => [point.series, point.label, point.value])).toEqual([
      ["codex", "< 0", 0],
      ["codex", "[0, 5)", 1],
      ["codex", "[5, 15]", 2],
      ["codex", "> 15", 0],
      ["claude-code", "< 0", 1],
      ["claude-code", "[0, 5)", 0],
      ["claude-code", "[5, 15]", 0],
      ["claude-code", "> 15", 1],
    ]);
  });

  it("gives shares within a group when normalized, and names missing observations", () => {
    const { points, details } = histogramPoints(columns, rows, {
      ...spec,
      normalize: "within_color",
    });
    expect(points[2]?.value).toBeCloseTo(2 / 3);
    expect(details.get(2)).toContainEqual({ label: "Missing observations", value: "1" });
    expect(details.get(2)).toContainEqual({ label: "Count", value: "2" });
  });

  it("leaves values outside the edges out without overflow", () => {
    const { points } = histogramPoints(columns, rows, { ...spec, color: null, overflow: false });
    expect(points.map((point) => point.value)).toEqual([1, 2]);
  });
});

describe("range bars", () => {
  it("spans each row from its start to its end, on a calendar when they are dates", () => {
    const { points, time, names } = rangePoints(
      ["topic_id", "topic_label", "start", "end"],
      [
        ["t1", "Tests", "2026-11-02", "2026-11-09"],
        ["t2", "Docs", "2026-11-05", "2026-11-20"],
      ],
      { type: "range_bar", x: "start", x_end: "end", y: "topic_id", color: "topic_id" },
    );
    expect(time).toBe(true);
    expect(points[0]).toMatchObject({
      label: "t1",
      series: "t1",
      from: Date.parse("2026-11-02T00:00:00Z"),
      value: Date.parse("2026-11-09T00:00:00Z"),
      row: 0,
    });
    expect(names.get("t2")).toBe("Docs");
  });
});

describe("row details", () => {
  it("names the hint's tooltip columns, or every column", () => {
    const columns = ["agent_machine", "messages"];
    expect(rowDetails(columns, ["Codex × Laptop", 60], ["messages"])).toEqual([
      { label: "messages", value: "60" },
    ]);
    expect(rowDetails(columns, ["Codex × Laptop", 60])).toHaveLength(2);
  });
});
