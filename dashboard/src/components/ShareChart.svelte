<script lang="ts">
import { PieChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// Pies and donuts on LayerChart: one slice per category, in the rows' order,
// coloured as the legend names it.
let {
  points,
  series,
  height,
  donut = false,
  onslice,
}: {
  points: readonly ChartPoint[];
  /** One entry per category, named by the category. */
  series: readonly SeriesEntry[];
  height: number;
  donut?: boolean;
  onslice?: (row: number) => void;
} = $props();

const config = $derived(
  Object.fromEntries(
    series.map((entry) => [entry.key, { label: entry.label, color: entry.color }]),
  ),
);
const slices = $derived(
  points.flatMap((point) => {
    const entry = series.find((item) => item.name === point.label);
    return entry
      ? [
          {
            key: entry.key,
            label: entry.label,
            value: point.value,
            color: entry.color,
            row: point.row,
          },
        ]
      : [];
  }),
);
</script>

<Chart.Container {config} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  <PieChart
    data={slices}
    key="key"
    label="label"
    value="value"
    c="color"
    innerRadius={donut ? 0.6 : 0}
    padAngle={0.01}
    padding={8}
    props={{ arc: { stroke: "var(--surface-page)", strokeWidth: 2 } }}
    onArcClick={(_event, detail) => {
      if (typeof detail.data?.row === "number") onslice?.(detail.data.row);
    }}
  >
    {#snippet tooltip()}
      <Chart.Tooltip hideLabel nameKey="key" />
    {/snippet}
  </PieChart>
</Chart.Container>
