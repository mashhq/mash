<script lang="ts">
import { agentNamed, agents } from "../lib/agents";
import type { ChartDetail } from "../lib/chartData";
import {
  displayName,
  grouped,
  heatmapGrid,
  type NativeKind,
  categories as ordered,
  seriesEntries,
  stackedRows,
} from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";
import type BarsChart from "./BarsChart.svelte";
import type HeatmapChart from "./HeatmapChart.svelte";
import type PointChart from "./PointChart.svelte";
import type RangeChart from "./RangeChart.svelte";
import type ShareChart from "./ShareChart.svelte";
import type TrendChart from "./TrendChart.svelte";

// The charts the dashboard draws from an Insights chart hint, one component
// per family of kinds, loaded when first drawn so LayerChart stays out of the
// first page load. InsightChart draws only word clouds, with Vega.
let {
  kind,
  points,
  title,
  height = 280,
  showLegend = true,
  horizontal = false,
  valueTitle = "",
  categoryTitle = "",
  seriesOrder,
  seriesLabel = displayName,
  categoryLabel = displayName,
  categories = [],
  ticks,
  integer = false,
  percent = false,
  time = false,
  axes = true,
  tooltip = true,
  details,
  onselect,
  onitem,
  onhover,
  onbrush,
}: {
  kind: NativeKind;
  points: readonly ChartPoint[];
  title: string;
  height?: number;
  showLegend?: boolean;
  /** Bars only: categories down the side and values along the bottom. */
  horizontal?: boolean;
  /** The value axis title, with its unit. */
  valueTitle?: string;
  /** The category axis title. */
  categoryTitle?: string;
  /** Series to colour first, in this order; the known agents when any series is one. */
  seriesOrder?: readonly string[];
  seriesLabel?: (series: string) => string;
  categoryLabel?: (label: string) => string;
  /** Stacked kinds: every category to show, in order, with or without values. */
  categories?: readonly string[];
  /** Heatmaps only: the column labels the axis names. */
  ticks?: readonly string[];
  /** Values are counts: whole numbers on the axis. */
  integer?: boolean;
  /** Values are shares of one: named as percentages. */
  percent?: boolean;
  /** Range bars only: positions are epoch milliseconds, drawn on a calendar. */
  time?: boolean;
  /** Draw axes, grid and tooltips; an illustration has none. */
  axes?: boolean;
  /** Heatmaps only: name the cell under the pointer. */
  tooltip?: boolean;
  /** What to show for a chosen mark; its category, series and value when absent. */
  details?: (point: ChartPoint) => readonly ChartDetail[];
  onselect?: (row: number) => void;
  /** The point behind the mark the reader clicked. */
  onitem?: (point: ChartPoint) => void;
  /** The point behind the mark under the pointer, or null when it leaves. */
  onhover?: (point: ChartPoint | null) => void;
  /** The first and last categories dragged across. */
  onbrush?: (range: readonly [string, string] | null) => void;
} = $props();

// Each family of kinds has its component, loaded when first drawn.
const drawings = {
  heatmap: () => import("./HeatmapChart.svelte"),
  trend: () => import("./TrendChart.svelte"),
  points: () => import("./PointChart.svelte"),
  share: () => import("./ShareChart.svelte"),
  range: () => import("./RangeChart.svelte"),
  bars: () => import("./BarsChart.svelte"),
};
const family = $derived(
  kind === "heatmap"
    ? "heatmap"
    : kind === "stacked_area" || kind === "line"
      ? "trend"
      : kind === "scatter"
        ? "points"
        : kind === "pie" || kind === "donut"
          ? "share"
          : kind === "range_bar"
            ? "range"
            : "bars",
);
const order = $derived(
  seriesOrder ??
    (points.some((point) => agentNamed(point.series) === point.series) ? Object.keys(agents) : []),
);
// A pie's slices are its categories.
const keyed = $derived(
  family === "share" ? points.map((point) => ({ ...point, series: point.label })) : points,
);
const series = $derived(
  seriesEntries(keyed, order, family === "share" ? categoryLabel : seriesLabel),
);
const along = $derived(
  categories.length || family !== "trend"
    ? categories
    : ordered(points.map((point) => point.label)),
);
const rows = $derived(
  family === "bars" || family === "trend" ? stackedRows(points, series, along) : [],
);
const layout = $derived(!grouped(points) ? "single" : kind === "stacked_bar" ? "stack" : "group");
const grid = $derived(heatmapGrid(points));
const byRow = $derived(new Map(points.map((point) => [point.row, point])));
// A bar coloured by its own category needs no legend.
const legend = $derived(
  showLegend &&
    series.length > 0 &&
    family !== "heatmap" &&
    family !== "range" &&
    (family === "share" || points.some((point) => point.series !== point.label)),
);
const format = (value: number): string =>
  percent
    ? value.toLocaleString(undefined, { style: "percent", maximumFractionDigits: 0 })
    : value.toLocaleString(undefined, { maximumFractionDigits: integer ? 0 : 1 });
let hovered = $state<ChartPoint | null>(null);
let pointer = $state({ x: 0, y: 0 });
let selected = $state<ChartPoint | null>(null);

function pick(row: number): void {
  const point = byRow.get(row);
  if (!point) return;
  selected = point;
  onitem?.(point);
  onselect?.(row);
}
function hover(point: ChartPoint | null): void {
  hovered = point;
  onhover?.(point);
}
</script>

<figure
  class="chart-view"
  aria-label={title}
  onpointermove={(event) => {
    const box = event.currentTarget.getBoundingClientRect();
    pointer = { x: event.clientX - box.left, y: event.clientY - box.top };
  }}
>
  {#if points.length === 0}
    <div class="empty" style:min-height="{height}px">Choose a numeric column to draw a chart.</div>
  {:else}
    <!-- The picture is named only once it is drawn, so a reader never finds an empty one. -->
    {#await drawings[family]()}
      <div class="waiting" style:min-height="{height}px" aria-hidden="true"></div>
    {:then drawing}
      <div class="plot" role="img" aria-label={title}>
        {#if family === "heatmap"}
          {@const Heatmap = drawing.default as typeof HeatmapChart}
          <Heatmap {grid} {height} {categoryLabel} {ticks} oncell={(cell) => pick(cell.row)} onhover={hover} />
        {:else if family === "trend"}
          {@const Trend = drawing.default as typeof TrendChart}
          <Trend area={kind === "stacked_area"} {rows} {points} {series} {height} {valueTitle} {categoryTitle} {categoryLabel} {format} {integer} {axes} onsegment={pick} />
        {:else if family === "points"}
          {@const Scatter = drawing.default as typeof PointChart}
          <Scatter {points} {series} {height} {valueTitle} {categoryTitle} {categoryLabel} {format} {axes} onpoint={pick} />
        {:else if family === "share"}
          {@const Share = drawing.default as typeof ShareChart}
          <Share points={keyed} {series} {height} donut={kind === "donut"} onslice={pick} />
        {:else if family === "range"}
          {@const Range = drawing.default as typeof RangeChart}
          <Range {points} {series} {height} {time} {categoryLabel} onbar={pick} />
        {:else}
          {@const Bars = drawing.default as typeof BarsChart}
          <Bars {layout} {rows} {points} {series} {height} {horizontal} {valueTitle} {categoryTitle} {categoryLabel} {format} {integer} onsegment={pick} {...onbrush ? { onrange: onbrush } : {}} />
        {/if}
      </div>
    {:catch}
      <p role="alert">The chart could not be drawn.</p>
    {/await}
  {/if}
  {#if legend}
    <div class="legend">
      {#each series as entry (entry.key)}<span><i style:background={entry.color}></i>{entry.label}</span>{/each}
    </div>
  {/if}
  {#if kind === "heatmap" && showLegend && valueTitle}
    <div class="ramp"><span>{valueTitle}</span><span>0</span><i></i><span>{grid.max.toLocaleString()}</span></div>
  {/if}
  {#if kind === "heatmap" && tooltip && hovered}
    <p class="tip" role="tooltip" style:left="{pointer.x}px" style:top="{pointer.y}px">
      <b>{categoryLabel(hovered.label)} · {hovered.series}</b><span>{hovered.value.toLocaleString()}</span>
    </p>
  {/if}
  {#if selected}
    <dl class="selected-values" aria-label="Selected chart values" aria-live="polite">
      {#if details}
        {#each details(selected) as entry (entry.label)}<div><dt>{entry.label}</dt><dd>{entry.value}</dd></div>{/each}
      {:else}
        <div><dt>{categoryLabel(selected.label)} · {seriesLabel(selected.series)}</dt><dd>{format(selected.value)} {valueTitle.toLowerCase()}</dd></div>
      {/if}
    </dl>
  {/if}
  {#if onselect && points.length}
    <details><summary>Inspect chart values</summary><div class="values">
      {#each points as point (point.row)}
        <button type="button" aria-label={`${point.label}, ${point.series}, ${point.value}`} onclick={() => onselect?.(point.row)}>{categoryLabel(point.label)} · {seriesLabel(point.series)}<strong>{point.value.toLocaleString()}</strong></button>
      {/each}
    </div></details>
  {/if}
</figure>

<style>
  figure { position: relative; margin: 0; min-width: 0; }
  .legend { display: flex; flex-wrap: wrap; justify-content: center; gap: 6px 16px; margin-top: 10px; color: var(--text-body); font-size: 12px; }
  .legend span { display: inline-flex; align-items: center; gap: 6px; }
  .legend i { width: 10px; height: 10px; border-radius: var(--radius-1); }
  .ramp { display: flex; align-items: center; justify-content: center; gap: 8px; margin-top: 10px; color: var(--text-muted); font-size: 12px; font-variant-numeric: tabular-nums; }
  .ramp span:first-child { color: var(--text-body); }
  .ramp i { width: 120px; height: 10px; border-radius: var(--radius-1); background: linear-gradient(to right, var(--surface-muted), var(--chart-1)); }
  .empty { display: grid; place-items: center; color: var(--text-muted); }
  .waiting { border-radius: var(--radius-4); background: var(--surface-well); }
  p[role="alert"] { color: var(--text-muted); }
  .tip { position: absolute; z-index: 2; display: grid; gap: 2px; margin: 0; padding: 6px 9px; border-radius: var(--radius-4); background: var(--surface-raised); box-shadow: var(--shadow-float); color: var(--text-muted); font-size: 12px; line-height: 1.35; white-space: nowrap; pointer-events: none; transform: translate(-50%, calc(-100% - 12px)); }
  .tip b { color: var(--text-strong); font-weight: var(--weight-strong); font-variant-numeric: tabular-nums; }
  .selected-values { display: flex; flex-wrap: wrap; gap: 12px 24px; padding: 12px; margin: 12px 0 0; background: var(--surface-muted); border-radius: var(--radius-3); font-size: 12px; }
  .selected-values dt { color: var(--text-muted); }
  .selected-values dd { margin: 4px 0 0; color: var(--text-body); overflow-wrap: anywhere; }
  details { margin-top: 16px; font-size: 12px; color: var(--text-muted); }
  summary { cursor: pointer; }
  .values { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 4px; max-height: 240px; overflow: auto; margin-top: 8px; }
  .values button { display: flex; justify-content: space-between; gap: 12px; text-align: left; padding: 8px; border: var(--border-outline); border-radius: var(--radius-3); background: var(--surface-raised); color: var(--text-body); }
  .values button:hover { background: var(--surface-hover); }
</style>
