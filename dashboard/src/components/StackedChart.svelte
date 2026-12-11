<script lang="ts">
import { AreaChart, BarChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry, StackedRow } from "../lib/chartView";

// Stacked bars and stacked areas on LayerChart: one row per category with
// each series' value under its key (lib/chartView.ts works them out).
let {
  area = false,
  rows,
  series,
  height,
  horizontal = false,
  valueTitle,
  categoryTitle,
  categoryLabel,
  integer,
  onsegment,
  onrange,
}: {
  area?: boolean;
  rows: readonly StackedRow[];
  series: readonly SeriesEntry[];
  height: number;
  horizontal?: boolean;
  valueTitle: string;
  categoryTitle: string;
  categoryLabel: (label: string) => string;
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
const layered = $derived(
  series.map((entry) => ({ key: entry.key, label: entry.label, color: entry.color })),
);
// Areas need positions along a continuous axis; categories become their index.
const indexed = $derived(rows.map((row, index) => ({ ...row, index })));
const value = (count: number): string =>
  count.toLocaleString(undefined, { maximumFractionDigits: integer ? 0 : 1 });
const category = (index: unknown): string =>
  typeof index === "number" ? categoryLabel(String(rows[index]?.label ?? "")) : "";
const valueTicks = $derived(
  integer
    ? (scale: { ticks?: (count: number) => number[] }) => scale.ticks?.(5).filter(Number.isInteger)
    : undefined,
);
const valueAxis = $derived({
  format: (count: number) => value(count),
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
    : { left: valueTitle ? 56 : 40, bottom: categoryTitle ? 44 : 24, top: 8, right: area ? 28 : 8 },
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

function segment(detail: { data: StackedRow; series: { key: string } }): void {
  const row = detail.data.rows[detail.series.key];
  if (row !== undefined) onsegment?.(row);
}
function brushed(range: readonly unknown[]): void {
  const [first, last] = [range[0], range.at(-1)];
  if (typeof first === "string" && typeof last === "string") onrange?.([first, last]);
}
</script>

<Chart.Container {config} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  {#if area}
    <AreaChart
      data={indexed}
      x="index"
      xDomain={[0, Math.max(0, rows.length - 1)]}
      series={layered}
      seriesLayout="stack"
      {padding}
      props={{
        xAxis: { format: category, tickOcclusion: true, label: categoryTitle, labelPlacement: "middle" },
        yAxis: valueAxis,
        area: { fillOpacity: 0.55, line: { strokeWidth: 1.5 } },
      }}
      onTooltipClick={(_event, detail) => {
        const first = layered.find((entry) => detail.data?.rows?.[entry.key] !== undefined);
        if (first) onsegment?.(detail.data.rows[first.key]);
      }}
    >
      {#snippet tooltip()}
        <Chart.Tooltip labelFormatter={(index: unknown) => category(index)} />
      {/snippet}
    </AreaChart>
  {:else}
    <BarChart
      data={rows}
      x={horizontal ? undefined : "label"}
      y={horizontal ? "label" : undefined}
      orientation={horizontal ? "horizontal" : "vertical"}
      series={layered}
      seriesLayout="stack"
      bandPadding={0.2}
      {padding}
      brush={onrange
        ? { axis: "x", zoomOnBrush: false, onBrushEnd: ({ brush }) => brushed(brush.x) }
        : false}
      props={{
        xAxis: horizontal ? valueAxis : categoryAxis,
        yAxis: horizontal ? categoryAxis : valueAxis,
      }}
      onBarClick={(_event, detail) => segment(detail)}
    >
      {#snippet tooltip()}
        <Chart.Tooltip labelFormatter={(label: unknown) => categoryLabel(String(label))} />
      {/snippet}
    </BarChart>
  {/if}
</Chart.Container>
