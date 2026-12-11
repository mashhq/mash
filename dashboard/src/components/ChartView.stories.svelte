<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { waitFor } from "storybook/test";
import { chartPoints } from "../lib/insightChart";
import { hourTicks, weekdays } from "../lib/reflectionCharts";
import { questionChart, usageCharts } from "../lib/usageCharts";
import { insightResult, usageResults } from "../stories/fixtures";
import ChartView from "./ChartView.svelte";

// The kinds the dashboard draws itself from an Insights chart hint, on
// LayerChart, from the demo's made-up history.
const weekly = chartPoints(
  insightResult.columns.map((column) => column.name),
  insightResult.rows,
  { kind: "stacked_bar", x: "week", y: "conversations", series: "agent" },
);
const usage = usageCharts(usageResults.usage);
const models = questionChart("models", usageResults.models);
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
<Story name="Stacked bars by day" args={{ title: usage.daily.title, points: usage.daily.points, height: 260, ...usage.daily.view }} />
<Story name="Horizontal stacked bars" args={{ title: models.title, points: models.points, height: 360, ...models.view }} />
<Story name="Stacked area" args={{ kind: "stacked_area" }} />
<Story name="Heatmap" args={{ kind: "heatmap", title: usage.byMachine.title, points: usage.byMachine.points, height: 300, ...usage.byMachine.view }} />
<Story name="Weekday and hour heatmap" args={{ kind: "heatmap", title: "Prompts by weekday and hour", points: month, height: 190, ticks: hourTicks }} />
<Story name="Heatmap cell selected" args={{ kind: "heatmap", title: "Prompts by weekday and hour", points: month, height: 190, ticks: hourTicks, onselect: () => {} }} play={pickCell} />
<Story name="Empty" args={{ points: [] }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ title: usage.daily.title, points: usage.daily.points, height: 260, ...usage.daily.view }} />
