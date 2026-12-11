import { afterEach, describe, expect, it, vi } from "vitest";
import { clusterScaleFixture } from "../stories/clusterScaleFixture";
import { clusterSpreadFixture } from "../stories/clusterSpreadFixture";
import { completeClusterCharts, mapChats } from "./clusterMap";
import { toScreen, wholeMap, zoomCamera } from "./mapCamera";
import {
  groupBox,
  type MapLayout,
  neutralColor,
  placeLabels,
  semanticLayout,
  sizeTable,
} from "./mapLayout";
import { regionLayout } from "./mapRegions";
import { defaultThemePresentation } from "./themeControls";
import { chartRows } from "./themeGroups";
import { presentThemes } from "./themePresentation";
import { parseThemeResult } from "./themes";

const now = Date.UTC(2026, 11, 7);
const frame = { width: 900, height: 560 };
afterEach(() => vi.unstubAllGlobals());

function result(count: number) {
  const original = parseThemeResult(clusterScaleFixture(now, count));
  const shown = presentThemes(completeClusterCharts(original), {
    ...defaultThemePresentation(),
    show_ungrouped: true,
  });
  return { original, shown };
}
function inFrame(layout: MapLayout): boolean {
  return [...layout.u, ...layout.v].every((value) => value >= -1 && value <= 1);
}

describe("the semantic map's layout", () => {
  it("places every chat inside the frame, coloured by its group", () => {
    const { original, shown } = result(600);
    const rows = chartRows(shown.charts.map);
    const chats = mapChats(original, rows);
    const layout = semanticLayout(rows, chats, frame);
    if (!layout) throw new Error("The map should have a layout.");
    expect(layout.rows).toHaveLength(600);
    expect(inFrame(layout)).toBe(true);
    for (const [index, row] of layout.rows.entries()) {
      const chat = chats.get(row);
      expect(layout.color[index]).toBe(chat?.color == null ? neutralColor : chat.color % 8);
    }
    // One name per group, at the middle of its chats.
    expect(layout.labels.map((label) => label.group).sort()).toEqual(
      original.summaries.map((group) => group.id).sort(),
    );
    const first = layout.labels[0];
    const box = first ? groupBox(layout, chats, first.group) : null;
    expect(box && first && first.u >= box.left && first.u <= box.right).toBe(true);
  });

  it("has nothing to place without coordinates", () => {
    expect(semanticLayout([{ x: "a", y: 1 }], new Map(), frame)).toBeNull();
    expect(semanticLayout([], new Map(), frame)).toBeNull();
  });
});

describe("the membership layout", () => {
  it("draws the groups that Vega places, with their names under them", async () => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const { original, shown } = result(1200);
    const chart = shown.charts.groups;
    if (!chart?.vega) throw new Error("Missing groups");
    const chats = mapChats(original, chartRows(chart));
    const layout = await regionLayout(chart.vega, chats, {} as HTMLElement, frame);
    expect(layout.rows).toHaveLength(1200);
    expect(new Set(layout.rows).size).toBe(1200);
    expect(inFrame(layout)).toBe(true);
    const neutral = layout.rows.filter((_, index) => layout.color[index] === neutralColor);
    expect(neutral).toHaveLength(original.ungrouped_count);
    expect(layout.labels.map((label) => label.group)).toContain("ungrouped");
    // Each group's name is below the middle of its chats.
    for (const label of layout.labels.filter((entry) => entry.group !== "ungrouped")) {
      const box = groupBox(layout, chats, label.group);
      if (!box) throw new Error("A named group has no chats.");
      expect(label.v).toBeLessThan((box.top + box.bottom) / 2);
    }
  });
});

describe("saved cluster panels", () => {
  it("become compact groups apart from each other, at every width", async () => {
    vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: () => "#777777" }));
    const original = parseThemeResult(clusterSpreadFixture(now));
    const shown = presentThemes(completeClusterCharts(original), defaultThemePresentation());
    const chart = shown.charts.groups;
    if (!chart?.vega) throw new Error("Missing groups");
    const chats = mapChats(original, chartRows(chart));
    for (const area of [frame, { width: 340, height: 391 }]) {
      const layout = await regionLayout(chart.vega, chats, {} as HTMLElement, area);
      expect(new Set(layout.rows).size).toBe(8);
      const groups = new Map<string, { x: number; y: number }[]>();
      for (const [index, row] of layout.rows.entries()) {
        const group = chats.get(row)?.group ?? "";
        const at = toScreen(wholeMap, area, layout.u[index] ?? 0, layout.v[index] ?? 0);
        groups.set(group, [...(groups.get(group) ?? []), at]);
      }
      const [first = [], second = []] = groups.values();
      expect([first.length, second.length]).toEqual([4, 4]);
      const distance = (a: { x: number; y: number }, b: { x: number; y: number }) =>
        Math.hypot(a.x - b.x, a.y - b.y);
      const within = Math.max(
        ...[first, second].flatMap((group) =>
          group.flatMap((a) => group.map((b) => distance(a, b))),
        ),
      );
      const between = Math.min(...first.flatMap((a) => second.map((b) => distance(a, b))));
      expect(within).toBeGreaterThan(5);
      expect(between).toBeGreaterThan(within);
    }
  });
});

describe("over the map", () => {
  const layout: MapLayout = {
    rows: [10, 11],
    u: new Float32Array([0, 0.02]),
    v: new Float32Array([0, 0]),
    color: new Uint8Array([0, 1]),
    size: new Uint16Array([0, 0]),
    sizes: [4],
    labels: [
      { group: "a", text: "A long group name", u: 0, v: 0, color: 0, weight: 9 },
      { group: "b", text: "Another name", u: 0.02, v: 0.01, color: 1, weight: 3 },
      { group: "c", text: "Off the map", u: 2, v: 0, color: 2, weight: 50 },
    ],
  };

  it("names only the groups that fit, larger ones first", () => {
    const measure = (text: string) => text.length * 7;
    const crowded = placeLabels(layout.labels, wholeMap, frame, measure);
    expect(crowded.map((placed) => placed.label.group)).toEqual(["a"]);
    // Closer in, the two names separate.
    const zoomed = zoomCamera(wholeMap, 30);
    expect(placeLabels(layout.labels, zoomed, frame, measure)).toHaveLength(2);
    // Nothing is drawn under the controls.
    const at = toScreen(wholeMap, frame, 0, 0);
    const avoid = [{ left: at.x - 5, top: at.y - 5, right: at.x + 5, bottom: at.y + 5 }];
    expect(placeLabels(layout.labels, wholeMap, frame, measure, avoid)).toEqual([]);
  });

  it("keeps a short list of point sizes", () => {
    const { sizes, index } = sizeTable([4, 4.1, 6, 4]);
    expect(sizes).toEqual([4, 6]);
    expect([...index]).toEqual([0, 0, 1, 0]);
  });
});
