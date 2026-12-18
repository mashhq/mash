// Read the month's heatmap and stored topic map over the reflection's scope.
import type { ChartPoint } from "./insightChart";
import type { HistorySelection } from "./insightScope";
import type { InsightQuery, InsightResult } from "./insights";
import type { ReflectionContext } from "./reflection";
import type { Period } from "./reflectionPeriod";
import type { ReportDefinition } from "./reportDocuments";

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
export function activityScope(
  period: Period,
  sources: MonthSources,
  scope?: ReportDefinition["scope"],
): Pick<InsightQuery, "nodes" | "selection"> {
  return {
    ...(scope?.nodes
      ? { nodes: scope.nodes }
      : sources
        ? { nodes: [...new Set(sources.map((source) => source.node))] }
        : {}),
    selection: {
      ...(scope
        ? {
            projects: scope.projects,
            agents: scope.agents,
            exporters: scope.exporters,
            sources: scope.sources,
            exclude_subagents: scope.exclude_subagents,
          }
        : {}),
      start: Date.parse(period.start),
      end: Date.parse(period.end),
    },
  };
}

export function activityQuery(
  period: Period,
  sources: MonthSources,
  scope?: ReportDefinition["scope"],
): InsightQuery {
  const local = "timezone($tz, m.created_at)";
  return {
    ...activityScope(period, sources, scope),
    sql: `SELECT extract(isodow FROM ${local})::int AS weekday,\n       extract(hour FROM ${local})::int AS hour,\n       count(*) AS prompts\nFROM messages m\nWHERE m.role = 'user' AND m.has_dialogue AND m.origin = 'person'\n  AND m.created_at IS NOT NULL\nGROUP BY 1, 2\nORDER BY 1, 2`,
    parameters: { tz: period.timeZone },
  };
}

export const weekdays = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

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

/** Every third hour is named, which a phone's width has room for. */
export const hourTicks = ["0", "3", "6", "9", "12", "15", "18", "21"];

export function monthTopicSelection(period: Period, sources: MonthSources): HistorySelection {
  return {
    start: Date.parse(period.start),
    end: Date.parse(period.end),
    ...(sources ? { sources: sources.map((source) => source.id) } : {}),
  };
}
