import { describe, expect, it } from "vitest";
import { clusterScaleFixture } from "../stories/clusterScaleFixture";
import { clusterSpreadFixture } from "../stories/clusterSpreadFixture";
import { clusterMapLimit, clusterMapSample, completeClusterCharts, mapChats } from "./clusterMap";
import { neutralColor } from "./mapLayout";
import { regionLayout } from "./mapRegions";
import { defaultThemePresentation } from "./themeControls";
import { chartRows } from "./themeGroups";
import { presentThemes } from "./themePresentation";
import { parseThemeResult, type ThemeResult } from "./themes";
import type { ThemeChart } from "./themeTypes";

const now = Date.UTC(2026, 11, 7);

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

describe("the membership layout", () => {
  it("lays out five thousand chats, each in its own place in the frame", () => {
    const original = parseThemeResult(clusterScaleFixture(now, 5000));
    const chart = chartOf(presented(original), "groups");
    const chats = mapChats(original, chartRows(chart));
    const layout = regionLayout(chartRows(chart), chats, { width: 1118, height: 693 });
    expect(layout.rows).toHaveLength(5000);
    expect(layout.rows.filter((_, index) => layout.color[index] === neutralColor)).toHaveLength(
      original.ungrouped_count,
    );
    const places = new Set(layout.rows.map((_, index) => `${layout.u[index]},${layout.v[index]}`));
    expect(places.size).toBe(5000);
    for (const [index] of layout.rows.entries()) {
      expect(Math.abs(layout.u[index] ?? 2)).toBeLessThanOrEqual(1);
      expect(Math.abs(layout.v[index] ?? 2)).toBeLessThanOrEqual(1);
    }
  });
});
