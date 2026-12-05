import { parse, type Spec, View } from "vega";
import { expressionInterpreter } from "vega-interpreter";
import { afterEach, expect, it, vi } from "vitest";
import { clusterSpreadFixture } from "../stories/clusterSpreadFixture";
import { clusterRegionSpec } from "./clusterRegions";
import { object, parseChart } from "./insights";
import { defaultThemePresentation } from "./themeControls";
import { presentThemes } from "./themePresentation";
import { parseThemeResult } from "./themes";
import { parseVegaChart, themedSpec } from "./vegaChart";

const host = {} as HTMLElement;
afterEach(() => vi.unstubAllGlobals());

it.each([320, 900])(
  "renders separated groups with canonical source rows at width %s",
  async (width) => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const result = parseThemeResult(clusterSpreadFixture(Date.now()));
    const chart = presentThemes(result, defaultThemePresentation()).charts.groups;
    if (!chart?.vega) throw new Error("Missing groups");
    const spec = themedSpec(chart.vega, host, width, 380, false);
    const view = new View(parse(spec as Spec, undefined, { ast: true }), {
      expr: expressionInterpreter,
      renderer: "none",
    });
    try {
      await view.runAsync();
      const points = view.data("points");
      expect(points).toHaveLength(8);
      expect(view.data("groups")).toHaveLength(2);
      expect(
        points.map((point) => [point.x, point.y, point.source_id, point.chat_id, point.__mash_row]),
      ).toEqual(chart.rows.map((row, index) => [row[0], row[1], row[4], row[5], index]));
      expect(
        points.every((point) => Number.isFinite(point.point_x) && Number.isFinite(point.point_y)),
      ).toBe(true);
      const svg = await view.toSVG();
      expect(svg).toContain("chat_points");
      expect(svg).toContain("Release");
      expect(svg).not.toContain('class="mark-group role-scope cell"');
    } finally {
      view.finalize();
    }
  },
);

it("keeps generic SQL field names and literal ungrouped categories", () => {
  vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: (name: string) => name }));
  const chart = clusterRegionSpec(
    [{ longitude: 2, latitude: 3, category: "ungrouped", __mash_row: 9 }],
    ["ungrouped"],
    "category",
    "longitude",
    "latitude",
  );
  const rebuilt = themedSpec(
    { ...chart, signals: [{ name: "bad", update: "1/0" }], marks: [{ type: "image" }] },
    host,
    320,
    380,
    false,
  ) as Spec;
  const data = (rebuilt.data as unknown[]).map(object);
  expect(data.find((source) => source.name === "rows")?.values).toEqual([
    { longitude: 2, latitude: 3, category: "ungrouped", __mash_row: 9 },
  ]);
  expect(data.find((source) => source.name === "hierarchy")?.values).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ __mash_row: 9, __mash_semantic_x: 2, __mash_semantic_y: 3 }),
    ]),
  );
  expect(rebuilt.scales).toEqual(
    expect.arrayContaining([expect.objectContaining({ domain: ["ungrouped"] })]),
  );
  expect(rebuilt.signals).not.toEqual(
    expect.arrayContaining([expect.objectContaining({ name: "bad" })]),
  );
  expect(rebuilt.marks).not.toEqual(
    expect.arrayContaining([expect.objectContaining({ type: "image" })]),
  );
  expect(
    parseChart({
      type: "scatter",
      x: "longitude",
      y: "latitude",
      color: "category",
      layout: "regions",
    })?.layout,
  ).toBe("regions");
});

it.each([
  { rows: [] },
  { rows: [{ x: 0, y: 0, cluster_id: null, __mash_row: 0 }] },
  { rows: [{ x: 0, y: 0, cluster_id: "one", __mash_row: 0 }] },
])("renders tiny or ungrouped selections without a projection", async ({ rows }) => {
  vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
  const spec = themedSpec(clusterRegionSpec(rows, ["one"]), host, 320, 380, false);
  const view = new View(parse(spec as Spec, undefined, { ast: true }), {
    expr: expressionInterpreter,
    renderer: "none",
  });
  try {
    await view.runAsync();
    const svg = await view.toSVG();
    expect(svg).not.toContain("NaN");
    expect(svg).toContain('aria-label="Grouped chats"');
    expect(svg).toContain('aria-label="Ungrouped chats"');
    if (rows.length) expect(svg).toContain('aria-label="Chat 0, ');
  } finally {
    view.finalize();
  }
});

it("bounds layout data and keeps external IO disabled", () => {
  const row = { x: 0, y: 0, cluster_id: "one", __mash_row: 0 };
  expect(() => clusterRegionSpec([row, row], ["one"])).toThrow("unique");
  expect(() => clusterRegionSpec(Array(10001).fill(row), ["one"])).toThrow("10000");
  expect(() => clusterRegionSpec([row], Array(101).fill("one"))).toThrow("100 color");
  expect(() =>
    clusterRegionSpec(
      [row],
      Array.from({ length: 100 }, (_, i) => String(i)),
    ),
  ).not.toThrow();
  expect(() =>
    clusterRegionSpec(
      Array.from({ length: 52 }, (_, i) => ({ ...row, cluster_id: String(i), __mash_row: i })),
      [],
    ),
  ).toThrow("51 groups");
  expect(() => clusterRegionSpec([{ ...row, x: Infinity }], ["one"])).toThrow("scalar");
  expect(() => clusterRegionSpec([{ ...row, x: "bad" }], ["one"])).toThrow("numeric");
  expect(() => clusterRegionSpec([{ ...row, x: null }], ["one"])).toThrow("numeric");
  const spec = clusterRegionSpec([row], ["one"]);
  expect(() => parseVegaChart({ ...spec, data: [{ url: "https://example.com" }] })).toThrow(
    "external",
  );
  expect(() => parseChart({ type: "scatter", x: "x", y: "y", layout: "unknown" })).toThrow(
    "layout",
  );
});
