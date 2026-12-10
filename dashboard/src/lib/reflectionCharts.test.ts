import { describe, expect, it } from "vitest";
import { insightFixture } from "../demo/insights";
import { themeFixture } from "../demo/themes";
import { completeClusterCharts, mapChats } from "./clusterMap";
import {
  activityPoints,
  activityQuery,
  activitySpec,
  monthSources,
  monthThemes,
  topicMap,
} from "./reflectionCharts";
import { periodChoices } from "./reflectionPeriod";
import { defaultThemePresentation } from "./themeControls";
import { chartRows } from "./themeGroups";
import { presentThemes } from "./themePresentation";
import { defaultThemeOptions } from "./themeScope";
import { parseThemeResult } from "./themes";

const now = Date.UTC(2026, 11, 9, 12);
const [, november] = periodChoices(now, "Europe/Berlin");
if (!november) throw new Error("No period");
const sources = [
  { id: "demo-laptop", node: "laptop" },
  { id: "demo-workstation", node: "workstation" },
];

describe("the month's weekday and hour heatmap", () => {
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
    const encoding = activitySpec(points)?.encoding as Record<string, { sort?: unknown }>;
    expect(encoding.y?.sort).toBeNull();
    expect(encoding.x?.sort).toBeNull();
  });
});

describe("the month's Themes requests", () => {
  it("select the period and the reflection's sources", () => {
    const timeline = monthThemes(november, sources, "timeline");
    expect(timeline.selection).toEqual({
      start: november.start,
      end: november.end,
      sources: ["demo-laptop", "demo-workstation"],
    });
    expect(timeline).toMatchObject({
      action: "topics",
      unit: "turn",
      timeline: { interval: "day" },
    });
    const map = monthThemes(november, null, "clusters");
    expect(map).toMatchObject({
      action: "clusters",
      unit: "chat",
      controls: { projection: "umap" },
    });
    expect(map.selection.sources).toBeNull();
    expect(map.limits?.max_response_bytes).toBeGreaterThan(1_000_000);
  });

  it("take the sources from the reflection's coverage", () => {
    expect(monthSources(null)).toBeNull();
  });
});

describe("the map coloured by the writeup's topics", () => {
  const clusters = parseThemeResult(
    themeFixture({ ...defaultThemeOptions("clusters"), selection: {} }, now),
  );
  const topics = [
    {
      name: "Sign-in",
      description: "",
      share: 0.2,
      chats: [
        { source_id: "demo-laptop", chat_id: "sign-in-tokens" },
        { source_id: "demo-workstation", chat_id: "mobile-keychain-follow-up" },
      ],
    },
    {
      name: "Billing",
      description: "",
      share: 0.1,
      chats: [{ source_id: "demo-laptop", chat_id: "sign-in-tokens" }],
    },
  ];

  it("gives each chat its first topic and leaves the rest ungrouped, in place", () => {
    const grouped = topicMap(clusters, topics);
    expect(grouped.summaries.map((summary) => [summary.id, summary.label])).toEqual([
      ["topic-0", "Sign-in"],
      ["topic-1", "Billing"],
    ]);
    expect(grouped.memberships["topic-0"]?.map((member) => member.ref.chat_id).sort()).toEqual([
      "mobile-keychain-follow-up",
      "sign-in-tokens",
    ]);
    expect(grouped.memberships["topic-1"]).toBeUndefined();
    const total = completeClusterCharts(clusters).charts.map?.rows.length ?? 0;
    expect(grouped.ungrouped_count).toBe(total - 2);
    const before = completeClusterCharts(clusters).charts.map?.rows ?? [];
    const after = grouped.charts.map?.rows ?? [];
    expect(after.map((row) => [row[0], row[1]])).toEqual(before.map((row) => [row[0], row[1]]));
  });

  it("draws topics in their colours and other chats in the neutral one", () => {
    const grouped = topicMap(clusters, topics);
    const shown = presentThemes(grouped, { ...defaultThemePresentation(), show_ungrouped: true });
    const chart = shown.charts.map;
    if (!chart) throw new Error("No map");
    const chats = [...mapChats(grouped, chartRows(chart)).values()];
    expect(chats).toHaveLength(chart.rows.length);
    const signIn = chats.find((chat) => chat.title === "Move sign-in to short-lived tokens");
    expect(signIn).toMatchObject({ group: "topic-0", label: "Sign-in", color: 0 });
    expect(
      chats.filter((chat) => chat.group === "ungrouped").every((chat) => chat.color === null),
    ).toBe(true);
    expect(signIn?.href).toContain("node=laptop");
  });
});
