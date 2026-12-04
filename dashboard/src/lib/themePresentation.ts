import { clusterRegionSpec } from "./clusterRegions";
import type { Scalar } from "./insights";
import type { ThemePresentation } from "./themeControls";
import { chartRows, groupedChart } from "./themeGroups";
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
      result.score_kind === "mixture"
        ? result.all_memberships[topic.id]
        : result.memberships[topic.id];
    for (const member of members ?? []) {
      for (const period of new Set(member.timestamps.map(week))) {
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
function chartSpec(
  spec: VegaChartSpec | null | undefined,
  values: readonly Record<string, Scalar>[],
  labels: Readonly<Record<string, string>>,
  idField: string,
  cloud: boolean,
  colorDomain: readonly string[],
): VegaChartSpec | null {
  if (!spec) return null;
  if (Array.isArray(spec.data)) return spec;
  const plot = spec.spec && typeof spec.spec === "object" ? (spec.spec as VegaChartSpec) : spec;
  const encoding = plot.encoding && typeof plot.encoding === "object" ? plot.encoding : {};
  const labelExpr = `${JSON.stringify(labels)}[datum.label] || datum.label`;
  const channels = {
    ...encoding,
    color: {
      field: idField,
      type: "nominal",
      title: null,
      scale: { domain: colorDomain },
      legend: spec.facet ? null : { labelExpr, values: Object.keys(labels) },
    },
    ...(idField === "cluster_id" &&
    "x" in encoding &&
    typeof encoding.x === "object" &&
    encoding.x &&
    "field" in encoding.x &&
    encoding.x.field === "x"
      ? {
          x: mapScale("x" in encoding ? encoding.x : null),
          y: mapScale("y" in encoding ? encoding.y : null),
          size: { condition: { test: "datum.cluster_id === 'ungrouped'", value: 30 }, value: 86 },
          opacity: {
            condition: { test: "datum.cluster_id === 'ungrouped'", value: 0.35 },
            value: 0.85,
          },
        }
      : {}),
  };
  return {
    ...spec,
    data: { values },
    ...(cloud
      ? {}
      : {
          ...(spec.facet && typeof spec.facet === "object"
            ? {
                facet: {
                  ...spec.facet,
                  sort: Object.keys(labels),
                  header: {
                    title: null,
                    labelExpr: `${JSON.stringify(labels)}[datum.value] || datum.value`,
                  },
                },
                spec: { ...plot, encoding: channels },
              }
            : { encoding: channels }),
        }),
  };
}
function mapScale(channel: unknown): unknown {
  if (!channel || typeof channel !== "object") return channel;
  const scale =
    "scale" in channel && channel.scale && typeof channel.scale === "object" ? channel.scale : {};
  return { ...channel, scale: { ...scale, zero: false } };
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
  const colorDomain = [...result.summaries.map((summary) => summary.id), "ungrouped"];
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
      const regions = result.kind === "clusters" && key === "groups";
      const rebuilt = presentation.show_excluded ? topicRows(result, key, summaries) : null;
      const selectedRows = (rebuilt ?? chart.rows)
        .map((row, index) => ({ row, index }))
        .filter(({ row }) => {
          if (cloud || idIndex < 0) return true;
          return String(row[idIndex] ?? "ungrouped") in labels;
        });
      const sourceRows = chartRows(chart);
      const rows = selectedRows.map(({ row }) =>
        row.map((value, index) =>
          index === labelIndex ? (labels[String(row[idIndex] ?? "ungrouped")] ?? value) : value,
        ),
      );
      const values = rows.map((row, index) => ({
        ...Object.fromEntries(
          chart.columns.map((column, index) => [column.name, row[index] ?? null]),
        ),
        ...(result.kind === "clusters"
          ? { cluster_id: regions ? (row[idIndex] ?? null) : (row[idIndex] ?? "ungrouped") }
          : {}),
        __mash_row:
          typeof sourceRows[selectedRows[index]?.index ?? index]?.__mash_row === "number"
            ? Number(sourceRows[selectedRows[index]?.index ?? index]?.__mash_row)
            : (selectedRows[index]?.index ?? index),
      }));
      const topic = cloud ? summaries.find((summary) => key === `wordcloud:${summary.id}`) : null;
      const native = regions
        ? clusterRegionSpec(
            values,
            result.summaries.map((group) => group.id),
          )
        : cloud
          ? colorWordcloud(chart.vega ?? null, presentation)
          : chart.vega;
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
          vega_lite: regions
            ? null
            : chartSpec(chart.vega_lite, values, labels, idField, cloud, colorDomain),
          ...(!regions && chart.vega === undefined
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
