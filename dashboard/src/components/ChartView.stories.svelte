<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { waitFor } from "storybook/test";
import { histogramPoints, rangePoints } from "../lib/chartData";
import { chartPoints } from "../lib/insightChart";
import { hourTicks, weekdays } from "../lib/reflectionCharts";
import { themeIllustration } from "../lib/themeIllustrations";
import { questionChart, usageCharts } from "../lib/usageCharts";
import { distributionResults, insightResult, usageResults } from "../stories/fixtures";
import ChartView from "./ChartView.svelte";

// Every kind the dashboard draws from an Insights chart hint, on LayerChart,
// from the demo's made-up history.
const weekly = chartPoints(
  insightResult.columns.map((column) => column.name),
  insightResult.rows,
  { kind: "stacked_bar", x: "week", y: "conversations", series: "agent" },
);
const usage = usageCharts(usageResults.usage);
const models = questionChart("models", usageResults.models);
const tools = questionChart("tools", usageResults.tools);
const columns = (result: { columns: readonly { name: string }[] }) =>
  result.columns.map((column) => column.name);
const horizontal = distributionResults.horizontal;
const machines = chartPoints(columns(horizontal), horizontal.rows, {
  kind: "bar",
  x: "agent_machine",
  y: "messages",
  series: "agent_machine",
});
const pie = distributionResults.pie;
const shares = chartPoints(columns(pie), pie.rows, {
  kind: "pie",
  x: "agent",
  y: "messages",
  series: "",
});
const spans = distributionResults.histogram;
const histogram = spans.visualization
  ? histogramPoints(columns(spans), spans.rows, spans.visualization)
  : { points: [], details: new Map() };
const shared = spans.visualization
  ? histogramPoints(columns(spans), spans.rows, { ...spans.visualization, normalize: null })
  : { points: [], details: new Map() };
// Made-up project phases over three weeks.
const phases = rangePoints(
  ["topic_id", "topic_label", "start", "end"],
  [
    ["t1", "Storage migration", "2026-11-02", "2026-11-10"],
    ["t2", "Search ranking", "2026-11-06", "2026-11-18"],
    ["t1", "Storage migration", "2026-11-16", "2026-11-21"],
    ["t3", "Dashboard charts", "2026-11-12", "2026-11-23"],
  ],
  { type: "range_bar", x: "start", x_end: "end", y: "topic_id", color: "topic_id" },
);
// Made-up response lengths against turn counts, two agents.
const scatter = Array.from({ length: 36 }, (_, index) => ({
  label: String(2 + ((index * 7) % 30)),
  series: index % 3 === 0 ? "claude-code" : "codex",
  value: 400 + ((index * 131) % 900) + (index % 3 === 0 ? 300 : 0),
  row: index,
}));
// A made-up month of prompts: busiest on weekday afternoons.
const month = weekdays.flatMap((series, day) =>
  Array.from({ length: 24 }, (_, hour) => ({
    label: String(hour),
    series,
    value: day < 5 && hour >= 9 && hour <= 18 ? ((day * 7 + hour * 3) % 11) + 2 : (hour * day) % 3,
    row: day * 24 + hour,
  })),
);
const { Story } = defineMeta({
  title: "Blocks/ChartView",
  component: ChartView,
  args: { kind: "stacked_bar", title: "Conversations by week", points: weekly },
});
async function pickBar({ canvasElement }: { canvasElement: HTMLElement }) {
  await waitFor(() => {
    const bars = [...canvasElement.querySelectorAll<SVGElement>(".lc-bar")];
    const bar = bars.find((item) => item.getBoundingClientRect().height > 2);
    if (!bar) throw new Error("Waiting for the histogram");
    bar.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  await waitFor(() => {
    const values = canvasElement.querySelector('[aria-label="Selected chart values"]');
    if (!values?.textContent?.includes("Count")) throw new Error("Waiting for bin counts");
  });
}
async function pickCell({ canvasElement }: { canvasElement: HTMLElement }) {
  await waitFor(() => {
    const cell = canvasElement.querySelector<SVGRectElement>('rect[role="graphics-symbol"]');
    if (!cell) throw new Error("Waiting for the heatmap");
    cell.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  await waitFor(() => {
    if (!canvasElement.querySelector('[aria-label="Selected chart values"]'))
      throw new Error("Waiting for the selected cell");
  });
}
</script>

<Story name="Stacked bars" args={{ onselect: () => {} }} />
<Story name="Grouped bars" args={{ kind: "bar" }} />
<Story name="Bars coloured by category" args={{ kind: "bar", title: horizontal.visualization?.title ?? "", points: machines, horizontal: true, valueTitle: "User messages", height: 200 }} />
<Story name="Horizontal grouped bars" args={{ kind: "bar", title: tools.title, points: tools.points, height: 420, ...tools.view }} />
<Story name="Histogram" args={{ kind: "histogram", title: "Recorded chat spans", points: shared.points, valueTitle: "Count", categoryTitle: "minutes", integer: true, details: (point: { row: number }) => shared.details.get(point.row) ?? [] }} />
<Story name="Histogram shares" args={{ kind: "histogram", title: "Recorded chat spans", points: histogram.points, valueTitle: "Share within group", categoryTitle: "minutes", percent: true }} />
<Story name="Histogram selected values" args={{ kind: "histogram", title: "Recorded chat spans", points: histogram.points, valueTitle: "Share within group", categoryTitle: "minutes", percent: true, details: (point: { row: number }) => histogram.details.get(point.row) ?? [] }} play={pickBar} />
<Story name="Line" args={{ kind: "line", valueTitle: "Conversations" }} />
<Story name="Scatter" args={{ kind: "scatter", title: "Response length by turns", points: scatter, valueTitle: "Characters", categoryTitle: "Turns" }} />
<Story name="Pie" args={{ kind: "pie", title: pie.visualization?.title ?? "", points: shares }} />
<Story name="Donut" args={{ kind: "donut", title: pie.visualization?.title ?? "", points: shares }} />
<Story name="Range bars" args={{ kind: "range_bar", title: "Project phases", points: phases.points, time: phases.time, categoryLabel: (label: string) => phases.names.get(label) ?? label, height: 200 }} />
<Story name="Illustration areas" args={{ kind: "stacked_area", title: "Illustration of themes changing over time", points: themeIllustration("topics"), axes: false, showLegend: false, height: 180 }} />
<Story name="Illustration points" args={{ kind: "scatter", title: "Illustration of chats grouped by similarity", points: themeIllustration("clusters"), axes: false, showLegend: false, height: 180 }} />
<Story name="Stacked bars by day" args={{ title: usage.daily.title, points: usage.daily.points, height: 260, ...usage.daily.view }} />
<Story name="Horizontal stacked bars" args={{ title: models.title, points: models.points, height: 360, ...models.view }} />
<Story name="Stacked area" args={{ kind: "stacked_area" }} />
<Story name="Heatmap" args={{ kind: "heatmap", title: usage.byMachine.title, points: usage.byMachine.points, height: 300, ...usage.byMachine.view }} />
<Story name="Weekday and hour heatmap" args={{ kind: "heatmap", title: "Prompts by weekday and hour", points: month, height: 190, ticks: hourTicks }} />
<Story name="Heatmap cell selected" args={{ kind: "heatmap", title: "Prompts by weekday and hour", points: month, height: 190, ticks: hourTicks, onselect: () => {} }} play={pickCell} />
<Story name="Empty" args={{ points: [] }} />
<Story name="Pie phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ kind: "pie", title: pie.visualization?.title ?? "", points: shares }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ title: usage.daily.title, points: usage.daily.points, height: 260, ...usage.daily.view }} />
