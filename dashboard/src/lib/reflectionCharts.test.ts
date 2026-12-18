import { describe, expect, it } from "vitest";
import { insightFixture } from "../demo/insights";
import { heatmapGrid } from "./chartView";
import {
  activityPoints,
  activityQuery,
  monthSources,
  monthTopicSelection,
} from "./reflectionCharts";
import { hourChatsQuery } from "./reflectionChats";
import { periodChoices } from "./reflectionPeriod";
import type { ReportDefinition } from "./reportDocuments";

const now = Date.UTC(2026, 11, 9, 12);
const [, november] = periodChoices(now, "Europe/Berlin");
if (!november) throw new Error("No period");
const sources = [
  { id: "demo-laptop", node: "laptop" },
  { id: "demo-workstation", node: "workstation" },
];

describe("the month's weekday and hour heatmap", () => {
  it("keeps every custom report filter in the heatmap and its chat drill-down", () => {
    const scope: ReportDefinition["scope"] = {
      nodes: ["daikon"],
      sources: ["hermes-source"],
      projects: ["https://github.com/example/project"],
      agents: ["custom"],
      exporters: ["hermes-engineer"],
      exclude_subagents: true,
    };
    const heatmap = activityQuery(november, sources, scope);
    const chats = hourChatsQuery(november, sources, 2, 16, scope);
    expect(heatmap.nodes).toEqual(["daikon"]);
    expect(heatmap.selection).toEqual({
      sources: scope.sources,
      projects: scope.projects,
      agents: scope.agents,
      exporters: scope.exporters,
      exclude_subagents: true,
      start: Date.parse(november.start),
      end: Date.parse(november.end),
    });
    expect(chats.nodes).toEqual(heatmap.nodes);
    expect(chats.selection).toEqual(heatmap.selection);
    expect(chats.parameters).toEqual({ tz: november.timeZone, weekday: 2, hour: 16 });
    expect(activityQuery(november, null, { ...scope, exporters: [] }).selection?.exporters).toEqual(
      [],
    );
  });

  it("counts the person's prompts over the period, in its time zone, on its machines", () => {
    const query = activityQuery(november, sources);
    expect(query.selection).toEqual({
      start: Date.parse("2026-10-31T23:00:00.000Z"),
      end: Date.parse("2026-11-30T23:00:00.000Z"),
    });
    expect(query.parameters).toEqual({ tz: "Europe/Berlin" });
    expect(query.nodes).toEqual(["laptop", "workstation"]);
    expect(query.sql).toContain("m.origin = 'person'");
    expect(query.sql).toContain("timezone($tz, m.created_at)");
    expect(activityQuery(november, null).nodes).toBeUndefined();
  });

  it("fills every weekday and hour, Monday and midnight first", () => {
    const result = insightFixture(activityQuery(november, null).sql, {}, now);
    const points = activityPoints({
      ...result,
      rows: [
        [2, 16, 9],
        [7, 0, 1],
      ],
    });
    expect(points).toHaveLength(7 * 24);
    expect(points[0]).toMatchObject({ series: "Mon", label: "0", value: 0 });
    expect(points.find((point) => point.series === "Tue" && point.label === "16")?.value).toBe(9);
    expect(points.at(-1)).toMatchObject({ series: "Sun", label: "23", value: 0 });
    expect(points.find((point) => point.series === "Sun" && point.label === "0")?.value).toBe(1);
    const grid = heatmapGrid(points);
    expect(grid.rows).toEqual(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
    expect(grid.columns).toEqual(Array.from({ length: 24 }, (_, hour) => String(hour)));
  });
});

describe("the month's stored topic selection", () => {
  it("select the period and the reflection's sources", () => {
    expect(monthTopicSelection(november, sources)).toEqual({
      start: Date.parse(november.start),
      end: Date.parse(november.end),
      sources: ["demo-laptop", "demo-workstation"],
    });
    expect(monthTopicSelection(november, null)).toEqual({
      start: Date.parse(november.start),
      end: Date.parse(november.end),
    });
  });

  it("take the sources from the reflection's coverage", () => {
    expect(monthSources(null)).toBeNull();
  });
});
