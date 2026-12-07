<script lang="ts">
import { untrack } from "svelte";
import { loader, type View } from "vega";
import embed, { type Result } from "vega-embed";
import { expressionInterpreter } from "vega-interpreter";
import { chartBrushRange } from "../lib/chartBrush";
import { type ChartKind, type ChartPoint, chartValues } from "../lib/insightChart";
import { parseVegaChart, pointSpec, themedSpec, type VegaChartSpec } from "../lib/vegaChart";

let {
  points = [],
  kind = "bar",
  title,
  onselect,
  showLegend = true,
  spec = null,
  height = 280,
  accentIndex,
  brushSignal,
  onbrush,
  signals,
  onsignals,
  onitem,
  onhover,
}: {
  points?: readonly ChartPoint[];
  kind?: ChartKind;
  title: string;
  onselect?: (row: number) => void;
  showLegend?: boolean;
  spec?: VegaChartSpec | null;
  height?: number;
  accentIndex?: number;
  brushSignal?: string;
  onbrush?: (range: readonly [number, number] | null) => void;
  /** Values for signals the chart defines, applied without drawing it again. */
  signals?: Readonly<Record<string, number>> | undefined;
  /** Called with the values the chart now shows, once it has drawn them. */
  onsignals?: (values: Readonly<Record<string, number>>) => void;
  /** The data behind the mark the reader clicked. */
  onitem?: (datum: Readonly<Record<string, unknown>>) => void;
  /** The data behind the mark under the pointer, or null when it leaves. */
  onhover?: (datum: Readonly<Record<string, unknown>> | null) => void;
} = $props();
let host = $state<HTMLDivElement>();
let width = $state(600);
let error = $state("");
let selectedValues = $state<readonly { label: string; value: string }[]>([]);
let view = $state.raw<View>();
function applySignals(target: View, values: Readonly<Record<string, number>>): boolean {
  let changed = false;
  for (const [name, value] of Object.entries(values)) {
    if (target.signal(name) === value) continue;
    target.signal(name, value);
    changed = true;
  }
  return changed;
}
$effect(() => {
  const target = view;
  const values = signals;
  if (!target || !values) return;
  // Pointer moves arrive faster than frames: draw the latest values once.
  const frame = requestAnimationFrame(() => {
    if (!applySignals(target, values)) return;
    void target.runAsync().then(() => {
      if (view === target) onsignals?.(values);
    });
  });
  return () => cancelAnimationFrame(frame);
});
const definition = $derived(spec ?? pointSpec(points, kind));

$effect(() => {
  const container = host;
  const chart = definition;
  const currentWidth = width;
  const currentHeight = height;
  const legend = showLegend;
  const select = onselect;
  const accent = accentIndex;
  const currentKind = kind;
  const rangeSignal = brushSignal;
  const selectRange = onbrush;
  if (!container) return;
  if (!chart || (!spec && points.length === 0)) {
    container.replaceChildren();
    error = "";
    return;
  }
  let disposed = false;
  let rendered: Result | undefined;
  let brushFrame: number | undefined;
  let removeBrushListeners: (() => void) | undefined;
  error = "";
  selectedValues = [];
  const localLoader = loader();
  localLoader.load = async () => {
    throw new Error("Charts use inline data only.");
  };
  localLoader.sanitize = async () => {
    throw new Error("External chart resources are disabled.");
  };
  async function render(container: HTMLDivElement): Promise<void> {
    if (!chart) return;
    try {
      // Canvas word measurements must use the same loaded fonts as the SVG text.
      await document.fonts.ready;
      if (currentKind === "wordcloud") {
        const font = getComputedStyle(container).getPropertyValue("--type-sans").trim();
        await document.fonts.load(`500 12px ${font}`);
      }
      if (disposed) return;
      parseVegaChart(chart);
      const target = document.createElement("div");
      const result = await embed(
        target,
        themedSpec($state.snapshot(chart), container, currentWidth, currentHeight, legend, accent),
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
      const initial = untrack(() => signals);
      if (initial && applySignals(result.view, initial)) await result.view.runAsync();
      if (disposed) {
        result.finalize();
        return;
      }
      container.replaceChildren(target);
      rendered = result;
      view = result.view;
      if (initial) onsignals?.(initial);
      const hover = onhover;
      if (hover) {
        result.view.addEventListener("mouseover", (_event, item) => hover(item?.datum ?? null));
        result.view.addEventListener("mouseout", () => hover(null));
      }
      let pointerStart: { id: number; x: number; y: number } | undefined;
      let dragged = false;
      if (rangeSignal && selectRange) {
        // Commit a range when the gesture ends, keeping requests out of pointer moves.
        result.view.addEventListener("pointerdown", (event) => {
          if (event instanceof PointerEvent)
            pointerStart = { id: event.pointerId, x: event.clientX, y: event.clientY };
          dragged = false;
        });
        const finishBrush = (event: PointerEvent): void => {
          if (!pointerStart || event.pointerId !== pointerStart.id) return;
          dragged = Math.hypot(event.clientX - pointerStart.x, event.clientY - pointerStart.y) > 4;
          pointerStart = undefined;
          if (!dragged) return;
          if (brushFrame !== undefined) cancelAnimationFrame(brushFrame);
          brushFrame = requestAnimationFrame(() => {
            if (!disposed) selectRange(chartBrushRange(result.view.signal(rangeSignal)));
          });
        };
        const cancelBrush = (): void => {
          pointerStart = undefined;
          dragged = false;
        };
        // A gesture still completes when its pointer has left the SVG.
        window.addEventListener("pointerup", finishBrush, true);
        window.addEventListener("pointercancel", cancelBrush, true);
        removeBrushListeners = () => {
          window.removeEventListener("pointerup", finishBrush, true);
          window.removeEventListener("pointercancel", cancelBrush, true);
        };
        result.view.addEventListener("dblclick", () => selectRange(null));
      }
      result.view.addEventListener("click", (_event, item) => {
        if (dragged) return;
        selectedValues = chartValues(item && "tooltip" in item ? item.tooltip : null);
        if (item?.datum && typeof item.datum === "object") onitem?.(item.datum);
        if (currentKind === "histogram") return;
        const row = item?.datum?.row ?? item?.datum?.__mash_row;
        if (typeof row === "number" && Number.isSafeInteger(row) && row >= 0) select?.(row);
      });
    } catch (reason) {
      if (!disposed) {
        container.replaceChildren();
        error = reason instanceof Error ? reason.message : "The chart could not be drawn.";
      }
    }
  }
  // Width bindings run in ResizeObserver. Draw on the next frame to avoid
  // feeding SVG layout changes back into that observer's current delivery.
  const frame = requestAnimationFrame(() => void render(container));
  return () => {
    disposed = true;
    cancelAnimationFrame(frame);
    if (brushFrame !== undefined) cancelAnimationFrame(brushFrame);
    removeBrushListeners?.();
    view = undefined;
    rendered?.finalize();
  };
});
</script>

<figure aria-label={title} bind:clientWidth={width}>
  {#if !definition}<div class="empty">Run this analysis again to draw its chart.</div>{/if}
  {#if definition && !spec && points.length === 0}<div class="empty">Choose a numeric column to draw a chart.</div>{/if}
  <div bind:this={host} class="chart" role="img" aria-label={title}></div>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if selectedValues.length}
    <dl class="selected-values" aria-label="Selected chart values" aria-live="polite">
      {#each selectedValues as entry (entry.label)}<div><dt>{entry.label}</dt><dd>{entry.value}</dd></div>{/each}
    </dl>
  {/if}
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
  .selected-values { display: flex; flex-wrap: wrap; gap: 12px 24px; padding: 12px; margin: 12px 0 0; background: var(--surface-muted); border-radius: var(--radius-3); font-size: 12px; }
  .selected-values dt { color: var(--text-muted); }
  .selected-values dd { margin: 4px 0 0; color: var(--text-body); overflow-wrap: anywhere; }
  details { margin-top: 16px; font-size: 12px; color: var(--text-muted); }
  summary { cursor: pointer; }
  .values { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 4px; max-height: 240px; overflow: auto; margin-top: 8px; }
  .values button { display: flex; justify-content: space-between; gap: 12px; text-align: left; padding: 8px; border: var(--border-outline); border-radius: var(--radius-3); background: var(--surface-raised); color: var(--text-body); }
  .values button:hover { background: var(--surface-hover); }
  .empty { display: grid; place-items: center; min-height: 230px; color: var(--text-muted); }
  p { color: var(--text-muted); }
</style>
