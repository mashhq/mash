import type { TopLevelSpec } from "vega-lite";
import { agentNamed, agents } from "./agents";
import type { ChartKind, ChartPoint } from "./insightChart";
import type { InsightFilters } from "./insightQueries";
import type { InsightResult, Scalar } from "./insights";
import type { UsageQuestion } from "./usageQueries";
import type { VegaChartSpec } from "./vegaChart";

type FilterPatch = Partial<InsightFilters>;
type ResultRow = Readonly<Record<string, Scalar>>;
type ChartDefinition = Omit<Extract<TopLevelSpec, { mark: unknown }>, "$schema" | "data">;
const rankedGroupLimit = 20;
interface PlotRow {
  readonly label: string;
  readonly series: string;
  readonly value: number;
  readonly filter: FilterPatch;
}
export interface UsageChart {
  readonly title: string;
  readonly note: string;
  readonly kind: ChartKind;
  readonly spec: VegaChartSpec;
  readonly points: readonly ChartPoint[];
  readonly filters: readonly FilterPatch[];
  readonly unavailable: readonly string[];
}

function rows(result: InsightResult): readonly ResultRow[] {
  return result.rows.map((row) =>
    Object.fromEntries(result.columns.map((column, index) => [column.name, row[index] ?? null])),
  );
}

function text(row: ResultRow, field: string): string {
  const value = row[field];
  return typeof value === "string" && value.length ? value : "Unknown";
}

function number(row: ResultRow, field: string): number | null {
  const value = row[field];
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function agentLabel(agent: string): string {
  const known = agentNamed(agent);
  return known ? agents[known].name : agent;
}

const agentLegend = {
  labelExpr: `${JSON.stringify(Object.fromEntries(Object.entries(agents).map(([id, agent]) => [id, agent.name])))}[datum.label] || datum.label`,
};

function agentColor(values: readonly PlotRow[], showLegend = true) {
  const present = [...new Set(values.map((value) => value.series))];
  const known = Object.keys(agents);
  const unknown = present.filter((agent) => !known.includes(agent)).sort();
  return {
    field: "series",
    type: "nominal" as const,
    title: null,
    scale: { domain: [...known, ...unknown] },
    legend: showLegend ? { ...agentLegend, values: present } : null,
  };
}

function chart(
  title: string,
  kind: ChartKind,
  values: readonly PlotRow[],
  definition: ChartDefinition,
  note = "",
  unavailable: readonly string[] = [],
): UsageChart {
  const points = values.map(({ label, series, value }, row) => ({ label, series, value, row }));
  return {
    title,
    note,
    kind,
    points,
    filters: values.map((value) => value.filter),
    unavailable,
    spec: {
      $schema: "https://vega.github.io/schema/vega-lite/v5.json",
      data: { values: points },
      ...definition,
    },
  };
}

function horizontal(
  axisTitle: string,
  agentSeries: readonly PlotRow[] | null = null,
  showLegend = true,
) {
  const counts = axisTitle === "Prompts" || axisTitle === "Messages";
  return {
    mark: { type: "bar", tooltip: true, cornerRadiusEnd: 3 },
    encoding: {
      x: {
        field: "value",
        type: "quantitative",
        title: axisTitle,
        scale: { zero: true },
        axis: counts ? { tickMinStep: 1, format: ",d" } : {},
      },
      y: {
        field: "label",
        type: "nominal",
        title: null,
        sort: null,
        axis: { labelLimit: 160 },
      },
      color: agentSeries
        ? agentColor(agentSeries, showLegend)
        : { field: "series", type: "nominal", title: null },
      tooltip: [
        { field: "label", title: "Group" },
        { field: "series", title: "Series" },
        { field: "value", type: "quantitative", title: axisTitle, format: counts ? ",d" : ",.1f" },
      ],
    },
  } satisfies ChartDefinition;
}

interface UsageCount {
  readonly day: string;
  readonly agent: string;
  readonly machine: string;
  readonly prompts: number;
}

function promptRows(result: InsightResult): readonly UsageCount[] {
  return rows(result).flatMap((row) => {
    const prompts = number(row, "prompts");
    if (prompts === null) return [];
    return [
      { day: text(row, "day"), agent: text(row, "agent"), machine: text(row, "machine"), prompts },
    ];
  });
}

function aggregate(
  values: readonly UsageCount[],
  group: (value: UsageCount) => readonly [string, string],
  filter: (label: string, series: string) => FilterPatch,
): readonly PlotRow[] {
  const totals = new Map<string, { label: string; series: string; value: number }>();
  for (const value of values) {
    const [label, series] = group(value);
    const key = JSON.stringify([label, series]);
    const previous = totals.get(key)?.value ?? 0;
    totals.set(key, { label, series, value: previous + value.prompts });
  }
  return [...totals.values()].map((value) => ({
    ...value,
    filter: filter(value.label, value.series),
  }));
}

export function usageCharts(result: InsightResult) {
  const values = promptRows(result);
  const daily = aggregate(
    values,
    (row) => [row.day, row.agent],
    (day, agent) => ({
      since: day,
      until: day,
      agent,
    }),
  ).toSorted((left, right) => left.label.localeCompare(right.label));
  const byAgent = aggregate(
    values,
    (row) => [row.agent, row.agent],
    (agent) => ({ agent }),
  )
    .toSorted((left, right) => right.value - left.value)
    .map((row) => ({ ...row, label: agentLabel(row.label) }));
  const byMachine = aggregate(
    values,
    (row) => [row.machine, row.agent],
    (machine, agent) => ({ machine, agent }),
  ).map((row) => ({ ...row, series: agentLabel(row.series) }));
  return {
    prompts: values.reduce((total, row) => total + row.prompts, 0),
    agents: new Set(values.map((row) => row.agent)).size,
    machines: new Set(values.map((row) => row.machine)).size,
    daily: chart("Prompts over time", "stacked_bar", daily, {
      mark: { type: "bar", tooltip: true },
      params: [{ name: "usage_range", select: { type: "interval", encodings: ["x"] } }],
      encoding: {
        x: {
          field: "label",
          type: "temporal",
          timeUnit: "utcyearmonthdate",
          title: null,
          scale: { type: "utc" },
          axis: { format: "%b %d", tickCount: 6, labelOverlap: "greedy" },
        },
        y: {
          field: "value",
          type: "quantitative",
          title: "Prompts",
          stack: "zero",
          scale: { zero: true },
          axis: { tickMinStep: 1, format: ",d" },
        },
        color: agentColor(daily),
        tooltip: [
          { field: "label", type: "temporal", title: "Day", format: "%Y-%m-%d" },
          { field: "series", title: "Agent" },
          { field: "value", type: "quantitative", title: "Prompts", format: "," },
        ],
      },
    }),
    byAgent: chart("By agent", "bar", byAgent, horizontal("Prompts", byAgent, false)),
    byMachine: chart("Agents by machine", "heatmap", byMachine, {
      mark: { type: "rect", tooltip: true, cornerRadius: 3 },
      encoding: {
        x: {
          field: "label",
          type: "nominal",
          title: null,
          axis: { labelAngle: -45, labelLimit: 100, labelPadding: 8 },
        },
        y: { field: "series", type: "nominal", title: null, axis: { labelLimit: 110 } },
        color: { field: "value", type: "quantitative", title: "Prompts", scale: { zero: true } },
        tooltip: [
          { field: "label", title: "Machine" },
          { field: "series", title: "Agent" },
          { field: "value", type: "quantitative", title: "Prompts", format: "," },
        ],
      },
    }),
  };
}

function modelChart(values: readonly ResultRow[]): UsageChart {
  const points = values.flatMap((row) => {
    const messages = number(row, "messages");
    if (messages === null) return [];
    return [
      {
        label: text(row, "model"),
        series: text(row, "agent"),
        value: messages,
        filter: { agent: text(row, "agent") },
      },
    ];
  });
  const unknown = values.reduce(
    (total, row) => total + (row.missing_model === true ? (number(row, "messages") ?? 0) : 0),
    0,
  );
  const totals = new Map<string, number>();
  for (const point of points) totals.set(point.label, (totals.get(point.label) ?? 0) + point.value);
  const ranked = [...totals].toSorted(
    (left, right) => right[1] - left[1] || left[0].localeCompare(right[0]),
  );
  const displayed = ranked
    .slice(0, rankedGroupLimit)
    .flatMap(([label]) => points.filter((point) => point.label === label));
  const ranking =
    ranked.length > rankedGroupLimit
      ? `Top ${rankedGroupLimit} of ${ranked.length.toLocaleString()} models by assistant messages. `
      : "";
  return chart(
    "Assistant messages by model",
    "stacked_bar",
    displayed,
    horizontal("Messages", displayed),
    `${ranking}${unknown.toLocaleString()} messages have no recorded model.`,
  );
}

function responseChart(values: readonly ResultRow[]): UsageChart {
  const points = values.flatMap((row) => {
    const mean = number(row, "mean_characters");
    if (mean === null) return [];
    const agent = text(row, "agent");
    return [{ label: agentLabel(agent), series: agent, value: mean, filter: { agent } }];
  });
  const responses = values.reduce((total, row) => total + (number(row, "responses") ?? 0), 0);
  return chart(
    "Average response length",
    "bar",
    points,
    horizontal("Characters", points, false),
    `Mean dialogue characters across ${responses.toLocaleString()} assistant messages.`,
  );
}

function sessionChart(values: readonly ResultRow[]): UsageChart {
  const points = values
    .toSorted((left, right) => (number(left, "bin_start") ?? 0) - (number(right, "bin_start") ?? 0))
    .flatMap((row) => {
      const count = number(row, "sessions");
      const start = number(row, "bin_start");
      if (count === null || start === null) return [];
      const end = number(row, "bin_end");
      const agent = text(row, "agent");
      return [
        {
          label: end === null ? `${start}+` : `${start}–${end}`,
          series: agent,
          value: count,
          filter: { agent },
        },
      ];
    });
  return chart(
    "Session spans",
    "stacked_bar",
    points,
    {
      mark: { type: "bar", tooltip: true, cornerRadiusEnd: 2 },
      encoding: {
        x: {
          field: "label",
          type: "ordinal",
          title: "Minutes",
          sort: null,
          axis: { labelAngle: -45, labelLimit: 70, labelPadding: 8, labelOverlap: false },
        },
        y: {
          field: "value",
          type: "quantitative",
          title: "Sessions",
          stack: "zero",
          scale: { zero: true },
          axis: { tickMinStep: 1, format: ",d" },
        },
        color: agentColor(points),
        tooltip: [
          { field: "label", title: "Minutes" },
          { field: "series", title: "Agent" },
          { field: "value", type: "quantitative", title: "Sessions", format: "," },
        ],
      },
    },
    "A gap over 30 minutes starts a new session. Spans run from the first to the last recorded event.",
  );
}

function durationChart(values: readonly ResultRow[], question: "turns" | "tools"): UsageChart {
  const turns = question === "turns";
  const meanField = turns ? "mean_seconds" : "mean_ms";
  const p95Field = turns ? "p95_seconds" : "p95_ms";
  const countField = turns ? "turns" : "calls";
  const measuredField = turns ? "timed_turns" : "measured_calls";
  const ranked = turns
    ? values
    : values.toSorted(
        (left, right) =>
          (number(right, meanField) ?? -Infinity) - (number(left, meanField) ?? -Infinity),
      );
  const displayed = new Set(ranked.slice(0, turns ? ranked.length : rankedGroupLimit));
  const points: PlotRow[] = [];
  const unavailable: string[] = [];
  let total = 0;
  let measured = 0;
  for (const row of ranked) {
    const agent = text(row, "agent");
    const project = typeof row.project === "string" ? row.project : "";
    const label = turns
      ? agentLabel(agent)
      : `${text(row, "tool_name")} · ${project || "Unknown project"}`;
    const mean = number(row, meanField);
    const p95 = number(row, p95Field);
    total += number(row, countField) ?? 0;
    measured += number(row, measuredField) ?? 0;
    const filter = turns ? { agent } : project ? { project } : {};
    if (displayed.has(row)) {
      if (mean !== null) points.push({ label, series: "Mean", value: mean, filter });
      if (p95 !== null) points.push({ label, series: "95th percentile", value: p95, filter });
    }
    if (mean === null && p95 === null) unavailable.push(label);
  }
  const definition = horizontal(turns ? "Seconds" : "Milliseconds");
  const measuredGroups = ranked.filter((row) => number(row, meanField) !== null).length;
  const ranking =
    !turns && measuredGroups > rankedGroupLimit
      ? `Top ${rankedGroupLimit} of ${measuredGroups.toLocaleString()} measured tool and project groups by mean duration. `
      : "";
  const note = turns
    ? `${measured.toLocaleString()} of ${total.toLocaleString()} turns have a recorded span. Elapsed time runs between recorded turn boundaries.`
    : `${ranking}${measured.toLocaleString()} of ${total.toLocaleString()} calls have measured durations.`;
  return chart(
    turns ? "Recorded turn spans" : "Tool durations",
    "bar",
    points,
    {
      ...definition,
      encoding: { ...definition.encoding, yOffset: { field: "series" } },
    },
    note,
    unavailable,
  );
}

export function questionChart(
  question: Exclude<UsageQuestion, "usage">,
  result: InsightResult,
): UsageChart {
  const values = rows(result);
  switch (question) {
    case "models":
      return modelChart(values);
    case "responses":
      return responseChart(values);
    case "sessions":
      return sessionChart(values);
    case "turns":
    case "tools":
      return durationChart(values, question);
  }
}
