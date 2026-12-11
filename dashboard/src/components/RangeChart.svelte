<script lang="ts">
import { BarChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// Range bars on LayerChart: one bar per row from where it starts to where it
// ends, down the side by category, on a calendar axis when they are times.
let {
  points,
  series,
  height,
  time,
  categoryLabel,
  onbar,
}: {
  points: readonly ChartPoint[];
  series: readonly SeriesEntry[];
  height: number;
  /** Positions are epoch milliseconds. */
  time: boolean;
  categoryLabel: (label: string) => string;
  onbar?: (row: number) => void;
} = $props();

const span = (point: ChartPoint) => {
  const [from, to] = [point.from ?? point.value, point.value];
  return time ? [new Date(from), new Date(to)] : [from, to];
};
// Each colour its own series of bars, laid over one another down the side.
const layered = $derived(
  series.map((entry) => ({
    key: entry.key,
    label: entry.label,
    color: entry.color,
    value: "span",
    data: points
      .filter((point) => point.series === entry.name)
      .map((point) => ({ label: point.label, span: span(point), row: point.row })),
  })),
);
const all = $derived(points.flatMap((point) => [point.from ?? point.value, point.value]));
const extent = $derived(
  time
    ? [new Date(Math.min(...all)), new Date(Math.max(...all))]
    : [Math.min(...all), Math.max(...all)],
);
const data: readonly Record<string, unknown>[] = $derived(
  [...new Set(points.map((point) => point.label))].map((label) => ({ label })),
);
const longest = $derived(Math.max(0, ...points.map((point) => categoryLabel(point.label).length)));
const date = (value: unknown): string =>
  value instanceof Date
    ? value.toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone: "UTC" })
    : typeof value === "number"
      ? value.toLocaleString()
      : "";
</script>

<Chart.Container config={{}} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  <BarChart
    {data}
    x="span"
    xDomain={extent}
    y="label"
    orientation="horizontal"
    series={layered}
    seriesLayout="overlap"
    bandPadding={0.25}
    padding={{ left: Math.min(260, 16 + longest * 6.2), bottom: 24, top: 4, right: 16 }}
    props={{
      xAxis: { format: date, tickOcclusion: true },
      yAxis: { format: (label: string) => categoryLabel(label) },
    }}
    onBarClick={(_event, detail) => {
      if (typeof detail.data?.row === "number") onbar?.(detail.data.row);
    }}
    tooltipContext={false}
  />
</Chart.Container>
