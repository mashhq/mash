<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { chartPoints } from "../lib/insightChart";
import { insightResult } from "../stories/fixtures";
import InsightChart from "./InsightChart.svelte";

const points = chartPoints(
  insightResult.columns.map((column) => column.name),
  insightResult.rows,
  { kind: "bar", x: "week", y: "conversations", series: "agent" },
);
const { Story } = defineMeta({
  title: "Blocks/InsightChart",
  component: InsightChart,
  args: { title: "Conversations by week", points },
});
</script>
<Story name="Stacked activity" args={{ kind: "stacked_bar" }} />
<Story name="Grouped bars" args={{ kind: "bar" }} />
<Story name="Line" args={{ kind: "line" }} />
<Story name="Scatter" args={{ kind: "scatter" }} />
<Story name="Heatmap" args={{ kind: "heatmap" }} />
<Story name="Empty" args={{ points: [] }} />
<Story name="Evidence interaction" args={{ onselect: () => {} }} />
