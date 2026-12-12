import type { Scalar } from "./insights";
import type { ThemePresentation } from "./themeControls";
import { groupedChart } from "./themeGroups";
import { analysisZone } from "./themeScope";
import type { ThemeResult, ThemeSource } from "./themes";
import { addDays, dayOf } from "./zoneDays";

export function sameThemeSources(
  left: readonly ThemeSource[],
  right: readonly ThemeSource[],
): boolean {
  if (
    !left.length ||
    left.length !== right.length ||
    [...left, ...right].some((source) => source.record_revision === null)
  )
    return false;
  const identity = (sources: readonly ThemeSource[]) =>
    sources
      .map((source) =>
        JSON.stringify([
          source.id,
          source.node,
          source.revision,
          source.record_revision,
          source.schema_version,
          source.coverage,
        ]),
      )
      .sort();
  return JSON.stringify(identity(left)) === JSON.stringify(identity(right));
}
/** The Monday beginning the week an instant falls in, in the analysis's zone. */
export function themeWeek(timestamp: number, timeZone: string): string {
  const day = dayOf(timestamp, timeZone);
  return addDays(day, -((new Date(Date.parse(day)).getUTCDay() + 6) % 7));
}
function topicRows(
  result: ThemeResult,
  key: string,
  summaries: ThemeResult["summaries"],
): readonly (readonly Scalar[])[] | null {
  if (result.kind !== "topics") return null;
  if (key === "summary") return summaries.map((topic) => [topic.id, topic.label, topic.value]);
  if (key !== "timeline") return null;
  const rows: Scalar[][] = [];
  const zone = analysisZone(result.provenance.request);
  for (const topic of summaries) {
    const totals = new Map<string, number>();
    const members =
      result.score_kind === "mixture"
        ? result.all_memberships[topic.id]
        : result.memberships[topic.id];
    for (const member of members ?? []) {
      const weeks = member.timestamps.map((time) => themeWeek(time, zone));
      for (const period of new Set(weeks)) {
        totals.set(
          period,
          (totals.get(period) ?? 0) + (result.score_kind === "mixture" ? (member.weight ?? 0) : 1),
        );
      }
    }
    for (const [period, value] of totals) rows.push([period, topic.id, topic.label, value]);
  }
  return rows.sort(
    (a, b) => String(a[0]).localeCompare(String(b[0])) || String(a[1]).localeCompare(String(b[1])),
  );
}
export function presentThemes(result: ThemeResult, presentation: ThemePresentation): ThemeResult {
  const summaries = result.summaries
    .filter((summary) => presentation.show_excluded || summary.qualification?.status !== "excluded")
    .map((summary) => ({
      ...summary,
      label:
        presentation.labels.find((entry) => entry.signature === summary.signature)?.label ??
        summary.label,
    }));
  const labels = Object.fromEntries(summaries.map((summary) => [summary.id, summary.label]));
  const idField = result.kind === "topics" ? "topic_id" : "cluster_id";
  if (result.kind === "clusters" && presentation.show_ungrouped && result.ungrouped_count)
    labels.ungrouped = "Ungrouped";
  const groups =
    result.kind === "clusters"
      ? groupedChart(result.charts.groups ?? result.charts.map)
      : undefined;
  const availableCharts = groups ? { ...result.charts, groups } : result.charts;
  const charts = Object.fromEntries(
    Object.entries(availableCharts).map(([key, chart]) => {
      const idIndex = chart.columns.findIndex((column) => column.name === idField);
      const labelIndex = chart.columns.findIndex((column) => column.name === "label");
      const cloud = key.startsWith("wordcloud:");
      const rebuilt = presentation.show_excluded ? topicRows(result, key, summaries) : null;
      const selectedRows = (rebuilt ?? chart.rows)
        .map((row, index) => ({ row, index }))
        .filter(({ row }) => {
          if (cloud || idIndex < 0) return true;
          return String(row[idIndex] ?? "ungrouped") in labels;
        });
      const rows = selectedRows.map(({ row }) =>
        row.map((value, index) =>
          index === labelIndex ? (labels[String(row[idIndex] ?? "ungrouped")] ?? value) : value,
        ),
      );
      const topic = cloud ? summaries.find((summary) => key === `wordcloud:${summary.id}`) : null;
      return [
        key,
        {
          ...chart,
          provenance: { ...(chart.provenance ?? result.provenance), presentation },
          rows,
          row_ids: selectedRows.map(({ index }) =>
            rebuilt ? index : (chart.row_ids?.[index] ?? index),
          ),
          visualization:
            chart.visualization && topic
              ? { ...chart.visualization, title: topic.label }
              : chart.visualization,
        },
      ];
    }),
  );
  return {
    ...result,
    summaries,
    charts,
    ungrouped_count: presentation.show_ungrouped ? result.ungrouped_count : 0,
  };
}
