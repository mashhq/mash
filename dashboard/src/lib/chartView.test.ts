import { describe, expect, it } from "vitest";
import {
  axisTitles,
  displayName,
  grouped,
  heatmapGrid,
  heatmapShade,
  nativeKind,
  seriesEntries,
  settingsFromSpec,
  specFromSettings,
  stackedRows,
} from "./chartView";
import type { ChartPoint } from "./insightChart";
import type { ChartSpec } from "./insights";

const point = (label: string, series: string, value: number, row: number): ChartPoint => ({
  label,
  series,
  value,
  row,
});

describe("which hints the dashboard draws itself", () => {
  it("draws every kind but word clouds, which have their own layout", () => {
    for (const kind of [
      "bar",
      "stacked_bar",
      "stacked_area",
      "range_bar",
      "line",
      "scatter",
      "heatmap",
      "pie",
      "donut",
      "histogram",
    ])
      expect(nativeKind(kind as never)).toBe(true);
    expect(nativeKind("wordcloud")).toBe(false);
  });

  it("puts bars side by side only where a category holds several series", () => {
    expect(grouped([point("a", "a", 1, 0), point("b", "b", 2, 1)])).toBe(false);
    expect(grouped([point("a", "x", 1, 0), point("a", "y", 2, 1)])).toBe(true);
  });

  it("reads horizontal bars with the category down the side", () => {
    const spec: ChartSpec = { type: "bar", x: "messages", y: "agent", orientation: "horizontal" };
    expect(settingsFromSpec(spec, [], [])).toMatchObject({ x: "agent", y: "messages" });
  });
});

describe("series colours", () => {
  it("colours named series first and the rest ascending, keeping colours when some are absent", () => {
    const points = [
      point("w1", "zeta", 1, 0),
      point("w1", "codex", 2, 1),
      point("w2", "alpha", 3, 2),
    ];
    const entries = seriesEntries(points, ["claude-code", "codex"], displayName);
    expect(entries.map((entry) => [entry.name, entry.label, entry.color])).toEqual([
      ["codex", "Codex", "var(--chart-2)"],
      ["alpha", "alpha", "var(--chart-3)"],
      ["zeta", "zeta", "var(--chart-4)"],
    ]);
    expect(entries.map((entry) => entry.key)).toEqual(["s0", "s1", "s2"]);
  });

  it("cycles the eight chart colours", () => {
    const points = Array.from({ length: 9 }, (_, index) => point("x", `s${index}`, 1, index));
    expect(seriesEntries(points).at(-1)?.color).toBe("var(--chart-1)");
  });
});

describe("stacked rows", () => {
  const points = [
    point("2026-11-02", "codex", 2, 0),
    point("2026-11-02", "claude-code", 3, 1),
    point("2026-11-04", "codex", 1, 2),
    point("2026-11-04", "codex", 4, 3),
  ];
  const series = seriesEntries(points);

  it("keeps the rows' category order, sums repeated points and remembers each segment's row", () => {
    const rows = stackedRows(points, series);
    const [claude, codex] = series.map((entry) => entry.key) as [string, string];
    expect(rows.map((row) => row.label)).toEqual(["2026-11-02", "2026-11-04"]);
    expect(rows[0]).toMatchObject({ [claude]: 3, [codex]: 2, rows: { [claude]: 1, [codex]: 0 } });
    expect(rows[1]).toMatchObject({ [claude]: 0, [codex]: 5, rows: { [codex]: 2 } });
  });

  it("places named categories without values, such as days without prompts", () => {
    const rows = stackedRows(points, series, ["2026-11-02", "2026-11-03", "2026-11-04"]);
    expect(rows.map((row) => row.label)).toEqual(["2026-11-02", "2026-11-03", "2026-11-04"]);
    expect(rows[1]?.rows).toEqual({});
  });
});

describe("heatmap grids", () => {
  it("orders numbers and dates ascending, keeps text in its order and marks empty places", () => {
    const grid = heatmapGrid([
      point("10", "Tue", 4, 0),
      point("2", "Mon", 1, 1),
      point("2", "Tue", 0, 2),
    ]);
    expect(grid.columns).toEqual(["2", "10"]);
    expect(grid.rows).toEqual(["Tue", "Mon"]);
    expect(grid.gaps).toEqual([{ label: "10", series: "Mon" }]);
    expect(grid.max).toBe(4);
    expect(
      heatmapGrid([point("2026-11-03", "a", 1, 0), point("2026-11-01", "a", 1, 1)]).columns,
    ).toEqual(["2026-11-01", "2026-11-03"]);
  });

  it("shades from the empty grid to the first chart colour", () => {
    expect(heatmapShade(0, 4)).toBe("color-mix(in srgb, var(--chart-1) 0%, var(--surface-muted))");
    expect(heatmapShade(4, 4)).toContain("var(--chart-1) 100%");
    expect(heatmapShade(1, 0)).toContain("var(--chart-1) 0%");
  });
});

describe("hints and the dashboard's chart settings", () => {
  const columns = [{ name: "machine" }, { name: "agent" }, { name: "prompts" }];
  const rows = [["laptop", "codex", 3]];

  it("reads a heatmap's category from y and its value from color", () => {
    const hint: ChartSpec = { type: "heatmap", x: "machine", y: "agent", color: "prompts" };
    const settings = settingsFromSpec(hint, columns, rows);
    expect(settings).toEqual({ kind: "heatmap", x: "machine", y: "prompts", series: "agent" });
    expect(specFromSettings(settings, "Prompts")).toEqual({ ...hint, title: "Prompts" });
  });

  it("reads other kinds directly and falls back to the first numeric column", () => {
    const hint: ChartSpec = { type: "stacked_bar", x: "machine", y: "prompts", color: "agent" };
    expect(settingsFromSpec(hint, columns, rows)).toEqual({
      kind: "stacked_bar",
      x: "machine",
      y: "prompts",
      series: "agent",
    });
    expect(settingsFromSpec(null, columns, rows)).toEqual({
      kind: "bar",
      x: "machine",
      y: "prompts",
      series: "",
    });
    expect(specFromSettings({ kind: "bar", x: "machine", y: "prompts", series: "" }, "T")).toEqual({
      type: "bar",
      x: "machine",
      y: "prompts",
      color: null,
      title: "T",
    });
  });

  it("reads horizontal stacked bars' category from y and their value from x", () => {
    const hint: ChartSpec = {
      type: "stacked_bar",
      x: "prompts",
      y: "machine",
      color: "agent",
      orientation: "horizontal",
      x_title: "Prompts",
    };
    expect(settingsFromSpec(hint, columns, rows)).toMatchObject({ x: "machine", y: "prompts" });
    expect(axisTitles(hint)).toEqual({ value: "Prompts", category: "" });
    expect(axisTitles({ ...hint, orientation: "vertical" })).toEqual({
      value: "",
      category: "Prompts",
    });
  });

  it("keeps the result's own hint when the settings still describe it", () => {
    const hint: ChartSpec = { type: "bar", x: "machine", y: "prompts", y_title: "Prompts" };
    expect(
      specFromSettings({ kind: "bar", x: "machine", y: "prompts", series: "", chart: hint }, "T"),
    ).toBe(hint);
  });
});
