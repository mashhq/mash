<script lang="ts">
import { agentNamed, agents } from "../lib/agents";
import {
  displayName,
  heatmapGrid,
  type NativeKind,
  seriesEntries,
  stackedRows,
} from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// The charts the dashboard draws itself from an Insights chart hint, one
// component per kind, loaded when first drawn so LayerChart stays out of the
// first page load. InsightChart still draws every other kind with Vega-Lite.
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
  tooltip = true,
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
  /** Heatmaps only: name the cell under the pointer. */
  tooltip?: boolean;
  onselect?: (row: number) => void;
  /** The point behind the mark the reader clicked. */
  onitem?: (point: ChartPoint) => void;
  /** The point behind the mark under the pointer, or null when it leaves. */
  onhover?: (point: ChartPoint | null) => void;
  /** The first and last categories dragged across. */
  onbrush?: (range: readonly [string, string] | null) => void;
} = $props();

// Each kind maps to its component; stacked bars and areas share one.
const heatmap = $derived(kind === "heatmap" ? import("./HeatmapChart.svelte") : null);
const stacked = $derived(kind === "heatmap" ? null : import("./StackedChart.svelte"));
const order = $derived(
  seriesOrder ??
    (points.some((point) => agentNamed(point.series) === point.series) ? Object.keys(agents) : []),
);
const series = $derived(seriesEntries(points, order, seriesLabel));
const rows = $derived(kind === "heatmap" ? [] : stackedRows(points, series, categories));
const grid = $derived(heatmapGrid(points));
const byRow = $derived(new Map(points.map((point) => [point.row, point])));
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
    {#if heatmap}
      {#await heatmap}
        <div class="waiting" style:min-height="{height}px" aria-hidden="true"></div>
      {:then { default: Heatmap }}
        <div class="plot" role="img" aria-label={title}><Heatmap {grid} {height} {categoryLabel} {ticks} oncell={(cell) => pick(cell.row)} onhover={hover} /></div>
      {:catch}
        <p role="alert">The chart could not be drawn.</p>
      {/await}
    {:else if stacked}
      {#await stacked}
        <div class="waiting" style:min-height="{height}px" aria-hidden="true"></div>
      {:then { default: Stacked }}
        <div class="plot" role="img" aria-label={title}><Stacked area={kind === "stacked_area"} {rows} {series} {height} {horizontal} {valueTitle} {categoryTitle} {categoryLabel} {integer} onsegment={pick} {...onbrush ? { onrange: onbrush } : {}} /></div>
      {:catch}
        <p role="alert">The chart could not be drawn.</p>
      {/await}
    {/if}
  {/if}
  {#if kind !== "heatmap" && showLegend && series.length > 0}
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
      <div><dt>{categoryLabel(selected.label)} · {seriesLabel(selected.series)}</dt><dd>{selected.value.toLocaleString()} {valueTitle.toLowerCase()}</dd></div>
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
