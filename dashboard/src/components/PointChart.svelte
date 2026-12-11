<script lang="ts">
import { ScatterChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// A scatter on LayerChart: one point per row at its label (a number, or a
// category placed by its order) and value, coloured by series.
let {
  points,
  series,
  height,
  valueTitle,
  categoryTitle,
  categoryLabel,
  format,
  axes = true,
  onpoint,
}: {
  points: readonly ChartPoint[];
  series: readonly SeriesEntry[];
  height: number;
  valueTitle: string;
  categoryTitle: string;
  categoryLabel: (label: string) => string;
  format: (value: number) => string;
  /** Draw axes, grid and tooltip; an illustration has none. */
  axes?: boolean;
  onpoint?: (row: number) => void;
} = $props();

const numeric = $derived(points.every((point) => Number.isFinite(Number(point.label))));
const labels = $derived([...new Set(points.map((point) => point.label))]);
const place = $derived(new Map(labels.map((label, index) => [label, index])));
const config = $derived(
  Object.fromEntries(
    series.map((entry) => [entry.key, { label: entry.label, color: entry.color }]),
  ),
);
const layered = $derived(
  series.map((entry) => ({
    key: entry.key,
    label: entry.label,
    color: entry.color,
    data: points
      .filter((point) => point.series === entry.name)
      .map((point) => ({
        ...point,
        x: numeric ? Number(point.label) : (place.get(point.label) ?? 0),
      })),
  })),
);
const position = (x: unknown): string =>
  typeof x !== "number" ? "" : numeric ? x.toLocaleString() : categoryLabel(labels[x] ?? "");
</script>

<Chart.Container {config} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  <ScatterChart
    x="x"
    y="value"
    series={layered}
    padding={axes
      ? { left: valueTitle ? 56 : 40, bottom: categoryTitle ? 44 : 24, top: 8, right: 16 }
      : { left: 4, bottom: 4, top: 4, right: 4 }}
    axis={axes}
    grid={axes}
    rule={false}
    {...axes ? {} : { tooltipContext: false }}
    props={{
      xAxis: { format: position, label: categoryTitle, labelPlacement: "middle", tickOcclusion: true },
      yAxis: { format: (value: number) => format(value), label: valueTitle, labelPlacement: "middle" },
      points: { r: axes ? 4 : 3, fillOpacity: 0.8 },
    }}
    onTooltipClick={(_event, detail) => {
      if (typeof detail.data?.row === "number") onpoint?.(detail.data.row);
    }}
  >
    {#snippet tooltip()}
      {#if axes}<Chart.Tooltip labelFormatter={(x: unknown) => position(x)} />{/if}
    {/snippet}
  </ScatterChart>
</Chart.Container>
