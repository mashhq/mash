<script lang="ts">
import { BarChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry, StackedRow } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// Bars on LayerChart: one row per category with each series' value under its
// key (lib/chartView.ts works them out), stacked or side by side. Where every
// category holds one series, each bar is drawn alone in its series' colour.
let {
  layout,
  rows,
  points,
  series,
  height,
  horizontal = false,
  valueTitle,
  categoryTitle,
  categoryLabel,
  format,
  integer,
  onsegment,
  onrange,
}: {
  layout: "stack" | "group" | "single";
  rows: readonly StackedRow[];
  points: readonly ChartPoint[];
  series: readonly SeriesEntry[];
  height: number;
  horizontal?: boolean;
  valueTitle: string;
  categoryTitle: string;
  categoryLabel: (label: string) => string;
  /** A value as the axis names it. */
  format: (value: number) => string;
  /** Values are counts: whole numbers on the axis. */
  integer: boolean;
  onsegment?: (row: number) => void;
  /** The first and last categories dragged across, when ranges are offered. */
  onrange?: (range: readonly [string, string]) => void;
} = $props();

const config = $derived(
  Object.fromEntries(
    series.map((entry) => [entry.key, { label: entry.label, color: entry.color }]),
  ),
);
// Stacks read each series from the category's row; bars side by side or
// alone draw each series from its own points, so a missing one leaves a gap.
const own = $derived(layout !== "stack");
const layered = $derived(
  series.map((entry) => ({
    key: entry.key,
    label: entry.label,
    color: entry.color,
    ...(own
      ? {
          value: "value",
          data: points
            // A zero draws nothing; LayerChart would draw it as a hairline.
            .filter((point) => point.series === entry.name && point.value !== 0)
            .map((point) => ({ label: point.label, value: point.value, row: point.row })),
        }
      : {}),
  })),
);
const data: readonly Record<string, unknown>[] = $derived(rows);
// Stacks find their extent themselves; drawn apart, the values set it.
const extent = $derived([
  Math.min(0, ...points.map((point) => point.value)),
  Math.max(0, ...points.map((point) => point.value)),
]);
const valueTicks = $derived(
  integer
    ? (scale: { ticks?: (count: number) => number[] }) => scale.ticks?.(5).filter(Number.isInteger)
    : undefined,
);
const valueAxis = $derived({
  format: (value: number) => format(value),
  label: valueTitle,
  labelPlacement: "middle" as const,
  ...(valueTicks ? { ticks: valueTicks } : {}),
});
// Room for the longest category name down the side, and for axis titles.
const longest = $derived(
  Math.max(0, ...rows.map((row) => categoryLabel(String(row.label)).length)),
);
const padding = $derived(
  horizontal
    ? {
        left: Math.min(220, 16 + longest * 6.2) + (categoryTitle ? 20 : 0),
        bottom: valueTitle ? 44 : 24,
        top: 4,
        right: 16,
      }
    : { left: valueTitle ? 56 : 40, bottom: categoryTitle ? 44 : 24, top: 8, right: 8 },
);
// Name about ten categories along the bottom, evenly; every one down the side.
const step = $derived(horizontal ? 1 : Math.max(1, Math.ceil(rows.length / 10)));
const categoryAxis = $derived({
  format: (label: string) => categoryLabel(label),
  label: categoryTitle,
  labelPlacement: "middle" as const,
  tickOcclusion: true,
  ticks: rows.filter((_, index) => index % step === 0).map((row) => row.label),
});

function segment(detail: { data: Record<string, unknown>; series: { key: string } }): void {
  const source = own
    ? detail.data.row
    : (detail.data.rows as StackedRow["rows"] | undefined)?.[detail.series.key];
  if (typeof source === "number") onsegment?.(source);
}
function brushed(range: readonly unknown[]): void {
  const [first, last] = [range[0], range.at(-1)];
  if (typeof first === "string" && typeof last === "string") onrange?.([first, last]);
}
</script>

<Chart.Container {config} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  <BarChart
    {data}
    x={horizontal ? (own ? "value" : undefined) : "label"}
    y={horizontal ? "label" : own ? "value" : undefined}
    {...own ? (horizontal ? { xDomain: extent } : { yDomain: extent }) : {}}
    orientation={horizontal ? "horizontal" : "vertical"}
    series={layered}
    seriesLayout={layout === "single" ? "overlap" : layout}
    bandPadding={0.2}
    groupPadding={0.08}
    {padding}
    brush={onrange
      ? { axis: "x", zoomOnBrush: false, onBrushEnd: ({ brush }) => brushed(brush.x) }
      : false}
    props={{
      xAxis: horizontal ? valueAxis : categoryAxis,
      yAxis: horizontal ? categoryAxis : valueAxis,
      // Each bar answers the pointer itself, so a click reaches the bar under
      // it rather than a band-wide hit area. Stacked segments keep their
      // dividing line; bars drawn apart need none.
      bars: { tooltip: true, ...(own ? { strokeWidth: 0 } : {}) },
    }}
    tooltipContext={{ mode: "manual" }}
    highlight={false}
    onBarClick={(_event, detail) => segment(detail)}
  >
    {#snippet tooltip()}
      <Chart.Tooltip labelFormatter={(label: unknown) => categoryLabel(String(label))} />
    {/snippet}
  </BarChart>
</Chart.Container>
