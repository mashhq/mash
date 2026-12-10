// The pictures on "Your month": the Insights charts the other tabs draw, asked
// for the month's period and the machines the reflection read. The weekday
// and hour heatmap is one read-only query; the project timeline and the map
// of related chats are the Themes analyses, which take a while.
import { completeClusterCharts } from "./clusterMap";
import type { ChartPoint } from "./insightChart";
import type { InsightQuery, InsightResult } from "./insights";
import type { ReflectionContext, ReflectionWriteup } from "./reflection";
import type { Period } from "./reflectionPeriod";
import { defaultThemeOptions, startingThemeQualification, withClusterBudget } from "./themeScope";
import type { ThemeMember, ThemeOptions, ThemeResult, ThemeSummary } from "./themeTypes";
import { pointSpec, type VegaChartSpec } from "./vegaChart";

/** The machines a month's charts cover: the sources its reflection read, or all of them. */
export type MonthSources = readonly { readonly id: string; readonly node: string }[] | null;

export function monthSources(context: ReflectionContext | null): MonthSources {
  const sources = context?.coverage.sources ?? [];
  return sources.length ? sources.map(({ id, node }) => ({ id, node })) : null;
}

/**
 * Prompts the person typed (user messages with dialogue whose origin is a
 * person, as Usage counts them), by weekday and hour in the period's time zone.
 */
export function activityQuery(period: Period, sources: MonthSources): InsightQuery {
  const local = "timezone($tz, m.created_at)";
  return {
    ...(sources ? { nodes: [...new Set(sources.map((source) => source.node))] } : {}),
    selection: { start: Date.parse(period.start), end: Date.parse(period.end) },
    sql: `SELECT extract(isodow FROM ${local})::int AS weekday,\n       extract(hour FROM ${local})::int AS hour,\n       count(*) AS prompts\nFROM messages m\nWHERE m.role = 'user' AND m.has_dialogue AND m.origin = 'person'\n  AND m.created_at IS NOT NULL\nGROUP BY 1, 2\nORDER BY 1, 2`,
    parameters: { tz: period.timeZone },
  };
}

const weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/**
 * Every weekday and hour, Monday first and midnight first, with the hours
 * nobody prompted counted as none, so the grid is whole and in order.
 */
export function activityPoints(result: InsightResult): readonly ChartPoint[] {
  const column = (name: string) => result.columns.findIndex((item) => item.name === name);
  const [day, hour, prompts] = [column("weekday"), column("hour"), column("prompts")];
  const counts = new Map<string, number>();
  for (const row of result.rows) {
    const [d, h, n] = [row[day], row[hour], row[prompts]];
    if (typeof d === "number" && typeof h === "number" && typeof n === "number")
      counts.set(`${d}:${h}`, (counts.get(`${d}:${h}`) ?? 0) + n);
  }
  return weekdays.flatMap((series, index) =>
    Array.from({ length: 24 }, (_, h) => ({
      label: String(h),
      series,
      value: counts.get(`${index + 1}:${h}`) ?? 0,
      row: index * 24 + h,
    })),
  );
}

/** The Insights heatmap, with its weekdays kept in the week's order. */
export function activitySpec(points: readonly ChartPoint[]): VegaChartSpec | null {
  const spec = pointSpec(points, "heatmap");
  const encoding = spec?.encoding as Record<string, object> | undefined;
  if (!spec || !encoding) return spec;
  return {
    ...spec,
    encoding: {
      ...encoding,
      x: {
        ...encoding.x,
        // Every third hour is named, which a phone's width has room for.
        axis: { title: null, labelAngle: 0, values: ["0", "3", "6", "9", "12", "15", "18", "21"] },
      },
      y: { ...encoding.y, sort: null },
      color: { ...encoding.color, legend: null },
    },
  };
}

/** The Themes request for the month: the project timeline by turn, or the map of chats. */
export function monthThemes(
  period: Period,
  sources: MonthSources,
  action: "timeline" | "clusters",
): ThemeOptions {
  const selection = {
    start: period.start,
    end: period.end,
    sources: sources ? sources.map((source) => source.id) : null,
  };
  const base = defaultThemeOptions(action === "timeline" ? "topics" : "clusters");
  const scoped: ThemeOptions = {
    ...base,
    selection,
    ...(base.controls
      ? {
          controls: { ...base.controls, qualification: startingThemeQualification(selection) },
        }
      : {}),
  };
  if (action === "clusters") return withClusterBudget(scoped);
  return {
    ...scoped,
    unit: "turn",
    timeline: { interval: "day", min_share: 0.15, min_units: 1 },
    limits: {
      max_units: 10_000,
      max_text_bytes: 8_000_000,
      timeout_ms: 120_000,
      max_response_bytes: 8_000_000,
    },
  };
}

const chatKey = (source: unknown, chat: unknown): string => JSON.stringify([source, chat]);

/**
 * The map of related chats grouped by the writeup's topics instead of the
 * run's own groups: each chat takes the first topic that names it, and a chat
 * in no topic is ungrouped, which the map draws in its neutral colour. The
 * points keep their places. Topics come in the order given, which sets their
 * colours.
 */
export function topicMap(
  result: ThemeResult,
  topics: readonly ReflectionWriteup["topics"][number][],
): ThemeResult {
  const complete = completeClusterCharts(result);
  const map = complete.charts.map;
  if (complete.kind !== "clusters" || !map) return complete;
  const owner = new Map<string, number>();
  topics.forEach((topic, index) => {
    for (const ref of topic.chats)
      if (!owner.has(chatKey(ref.source_id, ref.chat_id)))
        owner.set(chatKey(ref.source_id, ref.chat_id), index);
  });
  const idOf = (source: unknown, chat: unknown): string => {
    const index = owner.get(chatKey(source, chat));
    return index === undefined ? "ungrouped" : `topic-${index}`;
  };
  const members = Object.values(complete.memberships).flat();
  const memberships: Record<string, ThemeMember[]> = {};
  for (const member of members) {
    const id = idOf(member.ref.source_id, member.ref.chat_id);
    memberships[id] = [
      ...(memberships[id] ?? []),
      { ...member, cluster_id: id === "ungrouped" ? null : id },
    ];
  }
  const summaries: ThemeSummary[] = topics.map((topic, index) => ({
    id: `topic-${index}`,
    label: topic.name,
    signature: `topic:${topic.name}`,
    qualification: null,
    term_basis: "model",
    keywords: [],
    terms: [],
    value: memberships[`topic-${index}`]?.length ?? 0,
  }));
  const names = map.columns.map((item) => item.name);
  const [source, chat, cluster, label] = ["source_id", "chat_id", "cluster_id", "label"].map(
    (name) => names.indexOf(name),
  );
  const rows = map.rows.map((row) => {
    const id = idOf(row[source ?? -1], row[chat ?? -1]);
    const name = summaries.find((summary) => summary.id === id)?.label ?? "Ungrouped";
    return row.map((value, index) => (index === cluster ? id : index === label ? name : value));
  });
  return {
    ...complete,
    summaries,
    memberships,
    all_memberships: memberships,
    ungrouped_count: memberships.ungrouped?.length ?? 0,
    charts: { map: { ...map, rows } },
  };
}
