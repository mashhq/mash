<script lang="ts">
import { AreaChart, LineChart } from "layerchart";
import * as Chart from "$lib/components/ui/chart";
import type { SeriesEntry, StackedRow } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// Stacked areas and lines on LayerChart, across the categories in order:
// each category is placed by its index, so dates, numbers and names all run
// evenly along the bottom. Lines join only the categories a series has.
let {
  area = false,
  rows,
  points,
  series,
  height,
  valueTitle,
  categoryTitle,
  categoryLabel,
  format,
  integer,
  axes = true,
  onsegment,
}: {
  area?: boolean;
  rows: readonly StackedRow[];
  /** Lines only: the points behind them. */
  points: readonly ChartPoint[];
  series: readonly SeriesEntry[];
  height: number;
  valueTitle: string;
  categoryTitle: string;
  categoryLabel: (label: string) => string;
  format: (value: number) => string;
  integer: boolean;
  /** Draw axes, grid and tooltip; an illustration has none. */
  axes?: boolean;
  onsegment?: (row: number) => void;
} = $props();

const config = $derived(
  Object.fromEntries(
    series.map((entry) => [entry.key, { label: entry.label, color: entry.color }]),
  ),
);
const position = $derived(new Map(rows.map((row, index) => [row.label, index])));
const indexed = $derived(rows.map((row, index) => ({ ...row, index })));
// Each line its own points, so a category a series lacks is skipped, not zero.
const lines = $derived(
  series.map((entry) => ({
    key: entry.key,
    label: entry.label,
    color: entry.color,
    value: "value",
    data: points
      .filter((point) => point.series === entry.name)
      .map((point) => ({ ...point, index: position.get(point.label) ?? 0 }))
      .toSorted((left, right) => left.index - right.index),
  })),
);
const layered = $derived(
  series.map((entry) => ({ key: entry.key, label: entry.label, color: entry.color })),
);
const category = (index: unknown): string =>
  typeof index === "number" ? categoryLabel(String(rows[index]?.label ?? "")) : "";
const valueTicks = $derived(
  integer
    ? (scale: { ticks?: (count: number) => number[] }) => scale.ticks?.(5).filter(Number.isInteger)
    : undefined,
);
const xAxis = $derived({
  format: category,
  tickOcclusion: true,
  label: categoryTitle,
  labelPlacement: "middle" as const,
});
const yAxis = $derived({
  format: (value: number) => format(value),
  label: valueTitle,
  labelPlacement: "middle" as const,
  ...(valueTicks ? { ticks: valueTicks } : {}),
});
const padding = $derived(
  axes
    ? { left: valueTitle ? 56 : 40, bottom: categoryTitle ? 44 : 24, top: 8, right: 28 }
    : { left: 0, bottom: 0, top: 0, right: 0 },
);
const shared = $derived({
  x: "index",
  xDomain: [0, Math.max(0, rows.length - 1)],
  padding,
  axis: axes,
  grid: axes,
  rule: axes,
  ...(axes ? {} : { tooltipContext: false }),
});

function clicked(data: Record<string, unknown> | undefined): void {
  if (typeof data?.row === "number") {
    onsegment?.(data.row);
    return;
  }
  const sources = data?.rows as StackedRow["rows"] | undefined;
  const first = layered.find((entry) => sources?.[entry.key] !== undefined);
  if (first && sources) onsegment?.(sources[first.key] ?? 0);
}
</script>

<Chart.Container {config} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  {#if area}
    <AreaChart
      data={indexed}
      {...shared}
      series={layered}
      seriesLayout="stack"
      props={{ xAxis, yAxis, area: { fillOpacity: 0.55, line: { strokeWidth: 1.5 } } }}
      onTooltipClick={(_event, detail) => clicked(detail.data)}
    >
      {#snippet tooltip()}
        {#if axes}<Chart.Tooltip labelFormatter={(index: unknown) => category(index)} />{/if}
      {/snippet}
    </AreaChart>
  {:else}
    <LineChart
      {...shared}
      y="value"
      series={lines}
      points={{ r: 2.5 }}
      props={{ xAxis, yAxis, spline: { strokeWidth: 2 } }}
      onTooltipClick={(_event, detail) => clicked(detail.data)}
    >
      {#snippet tooltip()}
        <Chart.Tooltip labelFormatter={(index: unknown) => category(index)} />
      {/snippet}
    </LineChart>
  {/if}
</Chart.Container>
