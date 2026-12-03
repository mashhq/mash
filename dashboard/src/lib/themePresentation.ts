import type { Scalar } from "./insights";
import type { ThemePresentation } from "./themeControls";
import type { ThemeResult, ThemeSource } from "./themes";
import { colorWordcloud } from "./themeWordcloud";
import type { VegaChartSpec } from "./vegaChart";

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
function week(timestamp: number): string {
  const day = new Date(timestamp);
  day.setUTCHours(0, 0, 0, 0);
  day.setUTCDate(day.getUTCDate() - ((day.getUTCDay() + 6) % 7));
  return day.toISOString().slice(0, 10);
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
  for (const topic of summaries) {
    const totals = new Map<string, number>();
    const members =
      result.score_kind === "cosine_similarity"
        ? result.memberships[topic.id]
        : result.all_memberships[topic.id];
    for (const member of members ?? []) {
      for (const period of new Set(member.timestamps.map(week))) {
        totals.set(
          period,
          (totals.get(period) ?? 0) +
            (result.score_kind === "cosine_similarity" ? 1 : (member.weight ?? 0)),
        );
      }
    }
    for (const [period, value] of totals) rows.push([period, topic.id, topic.label, value]);
  }
  return rows.sort(
    (a, b) => String(a[0]).localeCompare(String(b[0])) || String(a[1]).localeCompare(String(b[1])),
  );
}
function chartSpec(
  spec: VegaChartSpec | null | undefined,
  values: readonly Record<string, Scalar>[],
  labels: Readonly<Record<string, string>>,
  idField: string,
  cloud: boolean,
): VegaChartSpec | null {
  if (!spec) return null;
  if (Array.isArray(spec.data)) return spec;
  const encoding = spec.encoding && typeof spec.encoding === "object" ? spec.encoding : {};
  return {
    ...spec,
    data: { values },
    ...(cloud
      ? {}
      : {
          encoding: {
            ...encoding,
            color: {
              field: idField,
              type: "nominal",
              title: null,
              scale: { domain: Object.keys(labels) },
              legend: { labelExpr: `${JSON.stringify(labels)}[datum.label] || datum.label` },
            },
          },
        }),
  };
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
  const charts = Object.fromEntries(
    Object.entries(result.charts).map(([key, chart]) => {
      const idIndex = chart.columns.findIndex((column) => column.name === idField);
      const labelIndex = chart.columns.findIndex((column) => column.name === "label");
      const cloud = key.startsWith("wordcloud:");
      const rebuilt = presentation.show_excluded ? topicRows(result, key, summaries) : null;
      const rows = (rebuilt ?? chart.rows)
        .filter((row) => {
          if (cloud || idIndex < 0) return true;
          return String(row[idIndex] ?? "ungrouped") in labels;
        })
        .map((row) =>
          row.map((value, index) =>
            index === labelIndex ? (labels[String(row[idIndex] ?? "ungrouped")] ?? value) : value,
          ),
        );
      const values = rows.map((row, __mash_row) => ({
        ...Object.fromEntries(
          chart.columns.map((column, index) => [column.name, row[index] ?? null]),
        ),
        ...(result.kind === "clusters" ? { cluster_id: row[idIndex] ?? "ungrouped" } : {}),
        __mash_row,
      }));
      const topic = cloud ? summaries.find((summary) => key === `wordcloud:${summary.id}`) : null;
      const native = cloud ? colorWordcloud(chart.vega ?? null, presentation) : chart.vega;
      return [
        key,
        {
          ...chart,
          provenance: { ...(chart.provenance ?? result.provenance), presentation },
          rows,
          visualization:
            chart.visualization && topic
              ? { ...chart.visualization, title: topic.label }
              : chart.visualization,
          vega_lite: chartSpec(chart.vega_lite, values, labels, idField, cloud),
          ...(chart.vega === undefined
            ? {}
            : { vega: native && topic ? { ...native, title: topic.label } : native }),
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
