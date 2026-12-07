import { parse, type Spec, View } from "vega";
import { expressionInterpreter } from "vega-interpreter";
import { compile, type TopLevelSpec } from "vega-lite";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clusterScaleFixture } from "../stories/clusterScaleFixture";
import { clusterSpreadFixture } from "../stories/clusterSpreadFixture";
import {
  clusterMapLimit,
  clusterMapSample,
  completeClusterCharts,
  mapChats,
  viewSignals,
  zoomableMapSpec,
} from "./clusterMap";
import { wholeMap, zoomViewport } from "./mapViewport";
import { defaultThemePresentation } from "./themeControls";
import { chartRows } from "./themeGroups";
import { presentThemes } from "./themePresentation";
import { parseThemeResult, type ThemeResult } from "./themes";
import type { ThemeChart } from "./themeTypes";
import { themedSpec } from "./vegaChart";

const now = Date.UTC(2026, 11, 7);
// Vega reports a failed layout through the console and draws what it has.
const logged = vi.spyOn(console, "error");
afterEach(() => {
  vi.unstubAllGlobals();
  expect(logged).not.toHaveBeenCalled();
  logged.mockClear();
});

function presented(original: ThemeResult, show_ungrouped = true): ThemeResult {
  return presentThemes(completeClusterCharts(original), {
    ...defaultThemePresentation(),
    show_ungrouped,
  });
}
function chartOf(result: ThemeResult, key: "groups" | "map"): ThemeChart {
  const chart = result.charts[key];
  if (!chart) throw new Error(`The result has no ${key} chart.`);
  return chart;
}
interface DrawnPoint {
  readonly row: number;
  readonly x: number;
  readonly y: number;
  readonly size: number;
  readonly stroked: boolean;
}
function record(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object") throw new Error("The scene is not as expected.");
  return value as Record<string, unknown>;
}
function entries(value: unknown): readonly Record<string, unknown>[] {
  if (!Array.isArray(value)) throw new Error("The scene is not as expected.");
  return value.map(record);
}
/** The points a view has drawn, read from its scene (which Vega's types do not describe). */
function drawnPoints(view: View, name?: string): readonly DrawnPoint[] {
  const frame = entries(record(record(view.scenegraph()).root).items)[0];
  const mark = entries(frame?.items).find((entry) =>
    name ? entry.name === name : entry.marktype === "symbol",
  );
  if (!mark) throw new Error("The view drew no points.");
  return entries(mark.items).map((item) => ({
    row: Number(record(item.datum).__mash_row),
    x: Number(item.x),
    y: Number(item.y),
    size: Number(item.size),
    stroked: Boolean(item.stroke),
  }));
}
async function drawn(spec: unknown, signals: Readonly<Record<string, number>> = {}): Promise<View> {
  const view = new View(parse(spec as Spec, undefined, { ast: true }), {
    expr: expressionInterpreter,
    renderer: "none",
  });
  for (const [name, value] of Object.entries(signals)) view.signal(name, value);
  await view.runAsync();
  return view;
}

describe("the complete cluster map", () => {
  it("plots every chat of the result where the server's chart holds a sample", () => {
    const original = parseThemeResult(clusterScaleFixture(now, 5000));
    expect(original.charts.map?.rows).toHaveLength(2000);
    const result = completeClusterCharts(original);
    const map = result.charts.map;
    expect(map?.rows).toHaveLength(5000);
    // Columns, provenance and the chart's settings are the server's own.
    expect(map?.columns).toEqual(original.charts.map?.columns);
    expect(map?.provenance).toEqual(original.charts.map?.provenance);
    expect(map?.visualization).toEqual(original.charts.map?.visualization);
    const members = Object.values(original.memberships).flat();
    const identities = (rows: readonly (readonly unknown[])[]) =>
      rows.map((row) => JSON.stringify([row[4], row[5], row[2], row[0], row[1], row[7]])).sort();
    expect(identities(map?.rows ?? [])).toEqual(
      identities(
        members.map((member) => [
          member.x,
          member.y,
          member.cluster_id,
          "",
          member.ref.source_id,
          member.ref.chat_id,
          null,
          member.title,
        ]),
      ),
    );
    // Both layouts draw all of them, and the hidden ungrouped ones leave together.
    const shown = presented(original);
    expect(shown.charts.groups?.rows).toHaveLength(5000);
    expect(clusterMapSample(shown, chartOf(shown, "groups"))).toBeNull();
    const grouped = presented(original, false);
    expect(grouped.charts.groups?.rows).toHaveLength(5000 - original.ungrouped_count);
    expect(clusterMapSample(grouped, chartOf(grouped, "groups"))).toBeNull();
  });

  it("keeps a complete chart, and the sample of a result beyond the layout's bound", () => {
    const small = parseThemeResult(clusterSpreadFixture(now));
    expect(completeClusterCharts(small).charts.map).toBe(small.charts.map);
    const original = parseThemeResult(clusterScaleFixture(now, 2400));
    const first = original.summaries[0]?.id ?? "";
    const crowd = Array.from({ length: clusterMapLimit }, () => original.memberships[first] ?? [])
      .flat()
      .slice(0, clusterMapLimit + 1);
    const large = { ...original, memberships: { ...original.memberships, [first]: crowd } };
    const kept = completeClusterCharts(large);
    expect(kept.charts.map?.rows).toHaveLength(2000);
    const sample = clusterMapSample(kept, chartOf(kept, "map"));
    expect(sample?.shown).toBe(2000);
    expect(sample?.total).toBeGreaterThan(clusterMapLimit);
    const topics = { ...original, kind: "topics" as const };
    expect(completeClusterCharts(topics)).toBe(topics);
  });

  it("describes each plotted row and where its chat opens", () => {
    const original = parseThemeResult(clusterScaleFixture(now, 300));
    const chart = presented(original).charts.groups;
    const chats = mapChats(original, chartRows(chart));
    expect(chats.size).toBe(300);
    const rows = chartRows(chart);
    const grouped = rows.find((row) => row.cluster_id === "group-1");
    const chat = chats.get(Number(grouped?.__mash_row));
    const node = original.provenance.sources[0]?.node ?? "";
    expect(chat).toMatchObject({
      title: grouped?.title,
      group: "group-1",
      label: "schema · migration",
      color: 1,
      href: `#/chat/${grouped?.chat_id}?node=${encodeURIComponent(node)}&message=`,
      project: expect.stringMatching(/^\/home\/demo\/projects\//),
      turn: null,
    });
    const loose = rows.find((row) => row.cluster_id === null);
    expect(chats.get(Number(loose?.__mash_row))).toMatchObject({
      group: "ungrouped",
      label: "Ungrouped",
      color: null,
    });
  });
});

describe("zooming the membership layout", () => {
  it("lays out five thousand chats without error and moves them with the view", async () => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const original = parseThemeResult(clusterScaleFixture(now, 5000));
    const chart = presented(original).charts.groups;
    if (!chart?.vega) throw new Error("Missing groups");
    const spec = themedSpec(chart.vega, {} as HTMLElement, 1118, 693, false);
    const view = await drawn(spec);
    try {
      const points = view.data("points");
      expect(points).toHaveLength(5000 - original.ungrouped_count);
      expect(view.data("ungrouped")).toHaveLength(original.ungrouped_count);
      // The frame keeps its size whatever the marks reach.
      expect([view.width(), view.height()]).toEqual([1118, 693]);
      const groups = view.data("groups");
      for (const point of points) {
        const group = groups.find((item) => item.__mash_key === point.__mash_parent);
        // Every chat is inside its own group's region.
        expect(
          Math.hypot(point.point_x - group.region_x, point.point_y - group.display_y),
        ).toBeLessThanOrEqual(group.display_r);
      }
      const places = new Set(points.map((point) => `${point.point_x},${point.point_y}`));
      expect(places.size).toBe(points.length);
      const item = (row: number) => {
        const found = drawnPoints(view, "chat_points").find((entry) => entry.row === row);
        if (!found) throw new Error("Missing point");
        return { x: found.x, y: found.y, size: found.size };
      };
      const row = points[0].__mash_row;
      const before = item(row);
      const zoomed = zoomViewport(wholeMap, 4, { x: 0.25, y: 0.5 });
      for (const [name, value] of Object.entries(viewSignals(zoomed, row)))
        view.signal(name, value);
      await view.runAsync();
      const after = item(row);
      expect(after.x).toBeCloseTo(before.x * 4 + zoomed.x * 1118);
      expect(after.y).toBeCloseTo(before.y * 4 + zoomed.y * 693);
      // Points separate: four times as far apart, under twice the size.
      expect(after.size / before.size).toBeLessThan(4);
      expect(view.data("selected").map((point) => point.__mash_row)).toEqual([row]);
      expect(view.data("selected_ungrouped")).toHaveLength(0);
    } finally {
      view.finalize();
    }
  });
});

describe("zooming the semantic map", () => {
  it("reads its position scales from the view and keeps its points and rows", async () => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const original = parseThemeResult(clusterScaleFixture(now, 600));
    const chart = presented(original).charts.map;
    const spec = zoomableMapSpec(chart?.vega_lite);
    if (!spec) throw new Error("The map should zoom.");
    const themed = themedSpec(spec, {} as HTMLElement, 800, 500, false) as TopLevelSpec;
    const view = await drawn(compile(themed).spec);
    try {
      const marks = () => drawnPoints(view);
      expect(marks()).toHaveLength(600);
      const before = new Map(marks().map((mark) => [mark.row, { x: mark.x, y: mark.y }]));
      const width = view.width();
      const height = view.height();
      // Every point starts inside the frame.
      for (const place of before.values()) {
        expect(place.x).toBeGreaterThanOrEqual(0);
        expect(place.x).toBeLessThanOrEqual(width);
        expect(place.y).toBeGreaterThanOrEqual(0);
        expect(place.y).toBeLessThanOrEqual(height);
      }
      const zoomed = zoomViewport(wholeMap, 3, { x: 0.8, y: 0.2 });
      for (const [name, value] of Object.entries(viewSignals(zoomed, 7))) view.signal(name, value);
      await view.runAsync();
      for (const mark of marks()) {
        const start = before.get(mark.row);
        if (!start) throw new Error("A point changed its row.");
        expect(mark.x).toBeCloseTo(start.x * 3 + zoomed.x * width, 5);
        expect(mark.y).toBeCloseTo(start.y * 3 + zoomed.y * height, 5);
      }
      expect(
        marks()
          .filter((mark) => mark.stroked)
          .map((mark) => mark.row),
      ).toEqual([7]);
    } finally {
      view.finalize();
    }
  });

  it("leaves a chart that is not one plain scatter as it is", () => {
    expect(zoomableMapSpec(null)).toBeNull();
    const original = parseThemeResult(clusterScaleFixture(now, 40));
    const spec = presented(original).charts.map?.vega_lite;
    expect(zoomableMapSpec({ ...spec, facet: { field: "cluster_id" } })).toBeNull();
    expect(zoomableMapSpec({ ...spec, data: { values: [{ x: "a", y: 1 }] } })).toBeNull();
    expect(zoomableMapSpec({ ...spec, data: { values: [] } })).toBeNull();
  });
});
