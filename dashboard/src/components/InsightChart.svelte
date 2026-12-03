<script lang="ts">
import { loader } from "vega";
import embed, { type Result } from "vega-embed";
import { expressionInterpreter } from "vega-interpreter";
import type { ChartKind, ChartPoint } from "../lib/insightChart";
import { parseVegaChart, pointSpec, themedSpec, type VegaChartSpec } from "../lib/vegaChart";

let {
  points = [],
  kind = "bar",
  title,
  onselect,
  showLegend = true,
  spec = null,
  height = 280,
}: {
  points?: readonly ChartPoint[];
  kind?: ChartKind;
  title: string;
  onselect?: (row: number) => void;
  showLegend?: boolean;
  spec?: VegaChartSpec | null;
  height?: number;
} = $props();
let host = $state<HTMLDivElement>();
let width = $state(600);
let error = $state("");
const definition = $derived(spec ?? pointSpec(points, kind));

$effect(() => {
  const container = host;
  const chart = definition;
  const currentWidth = width;
  const currentHeight = height;
  const legend = showLegend;
  const select = onselect;
  if (!container || (!spec && points.length === 0)) return;
  let disposed = false;
  let rendered: Result | undefined;
  error = "";
  const localLoader = loader();
  localLoader.load = async () => {
    throw new Error("Charts use inline data only.");
  };
  localLoader.sanitize = async () => {
    throw new Error("External chart resources are disabled.");
  };
  async function render(container: HTMLDivElement): Promise<void> {
    try {
      parseVegaChart(chart);
      const target = document.createElement("div");
      const result = await embed(
        target,
        themedSpec($state.snapshot(chart), container, currentWidth, currentHeight, legend),
        {
          actions: false,
          renderer: "svg",
          loader: localLoader,
          ast: true,
          expr: expressionInterpreter,
          defaultStyle: false,
          tooltip: false,
        },
      );
      if (disposed) {
        result.finalize();
        return;
      }
      container.replaceChildren(target);
      rendered = result;
      result.view.addEventListener("click", (_event, item) => {
        const row = item?.datum?.row ?? item?.datum?.__mash_row;
        if (typeof row === "number" && Number.isSafeInteger(row) && row >= 0) select?.(row);
      });
    } catch (reason) {
      if (!disposed)
        error = reason instanceof Error ? reason.message : "The chart could not be drawn.";
    }
  }
  void render(container);
  return () => {
    disposed = true;
    rendered?.finalize();
  };
});
</script>

<figure aria-label={title} bind:clientWidth={width}>
  {#if !spec && points.length === 0}<div class="empty">Choose a numeric column to draw a chart.</div>{/if}
  <div bind:this={host} class="chart" role="img" aria-label={title}></div>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if onselect && points.length}
    <details><summary>Inspect chart values</summary><div class="values">
      {#each points as point (point.row)}
        <button type="button" aria-label={`${point.label}, ${point.series}, ${point.value}`} onclick={() => onselect?.(point.row)}>{point.label} · {point.series}<strong>{point.value.toLocaleString()}</strong></button>
      {/each}
    </div></details>
  {/if}
</figure>

<style>
  figure { margin: 0; min-width: 0; }
  .chart { width: 100%; min-width: 0; overflow: hidden; }
  .chart :global(svg) { display: block; max-width: 100%; }
  details { margin-top: 16px; font-size: 12px; color: var(--text-muted); }
  summary { cursor: pointer; }
  .values { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 4px; max-height: 240px; overflow: auto; margin-top: 8px; }
  .values button { display: flex; justify-content: space-between; gap: 12px; text-align: left; padding: 8px; border: var(--border-outline); border-radius: var(--radius-3); background: var(--surface-raised); color: var(--text-body); }
  .values button:hover { background: var(--surface-hover); }
  .empty { display: grid; place-items: center; min-height: 230px; color: var(--text-muted); }
  p { color: var(--text-muted); }
</style>
