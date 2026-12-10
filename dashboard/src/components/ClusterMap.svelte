<script lang="ts">
import ArrowCounterClockwiseIcon from "phosphor-svelte/lib/ArrowCounterClockwiseIcon";
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import CornersInIcon from "phosphor-svelte/lib/CornersInIcon";
import CornersOutIcon from "phosphor-svelte/lib/CornersOutIcon";
import MinusIcon from "phosphor-svelte/lib/MinusIcon";
import PlusIcon from "phosphor-svelte/lib/PlusIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { type MapChat, viewSignals, zoomableMapSpec } from "../lib/clusterMap";
import { isClusterRegions } from "../lib/clusterRegions";
import { mapGestures } from "../lib/mapGestures";
import {
  fitViewport,
  type MapPoint,
  type MapViewport,
  maxMapScale,
  panViewport,
  sameViewport,
  wholeMap,
  zoomViewport,
} from "../lib/mapViewport";
import type { ThemeChart } from "../lib/themeTypes";
import InsightChart from "./InsightChart.svelte";

// The map of related chats, as a place to explore: the whole picture first,
// then closer, down to one chat that opens in the dashboard. Zooming moves
// the points apart and leaves their size nearly alone, so a crowded group
// separates into its chats.
let {
  chart,
  chats,
  unit = "chat",
  title = "Related chats",
  view = $bindable(wholeMap),
  selected = $bindable(null),
  ongroup,
}: {
  /** The presented `groups` or `map` chart of a cluster result. */
  chart: ThemeChart;
  /** What each plotted row is (`mapChats`), by row identity. */
  chats: ReadonlyMap<number, MapChat>;
  unit?: "chat" | "turn";
  title?: string;
  view?: MapViewport;
  /** The row identity of the selected point. */
  selected?: number | null;
  /** Show everything in a group (a group ID, or "ungrouped"); without it a group is only named. */
  ongroup?: ((group: string) => void) | null | undefined;
} = $props();

let frame = $state<HTMLElement>();
let stage = $state<HTMLDivElement>();
let width = $state(0);
let stageHeight = $state(0);
let full = $state(false);
let hover = $state.raw<{ chat: MapChat; x: number; y: number } | null>(null);
let pointer: MapPoint = { x: 0, y: 0 };
const canFill = typeof document !== "undefined" && document.fullscreenEnabled;

const regions = $derived(chart.vega != null && isClusterRegions(chart.vega));
const scatter = $derived(regions ? null : zoomableMapSpec(chart.vega_lite));
const spec = $derived((regions ? chart.vega : (scatter ?? chart.vega_lite)) ?? null);
const zoomable = $derived(regions || scatter !== null);
const chat = $derived(selected === null ? null : (chats.get(selected) ?? null));
// Moving the map redraws thousands of points, which is too slow to do on
// every frame of a gesture. The picture already drawn follows the gesture as
// a whole (`shift`), and the chart draws the new view once it settles.
let settled = $state.raw(untrack(() => view));
let drawn = $state.raw(untrack(() => view));
let held = $state(false);
$effect(() => {
  const next = view;
  // A press may pause without ending; redrawing under it would stall the drag.
  if (held) return;
  const timer = setTimeout(() => {
    settled = next;
  }, 120);
  return () => clearTimeout(timer);
});
const signals = $derived(zoomable ? viewSignals(settled, chat ? chat.row : null) : undefined);
const shift = $derived.by(() => {
  if (sameViewport(view, drawn)) return "none";
  const scale = view.scale / drawn.scale;
  const x = (view.x - drawn.x * scale) * 100;
  const y = (view.y - drawn.y * scale) * 100;
  return `translate(${x}%, ${y}%) scale(${scale})`;
});
function showing(values: Readonly<Record<string, number>>): void {
  drawn = {
    scale: values.viewScale ?? 1,
    x: values.viewX ?? 0,
    y: values.viewY ?? 0,
  };
}
// Sized from its own width alone: a phone's window height changes as it scrolls.
const height = $derived(
  full
    ? Math.max(320, stageHeight)
    : Math.round(
        width < 600
          ? Math.min(520, Math.max(340, width * 1.15))
          : Math.min(720, Math.max(440, width * 0.62)),
      ),
);

function box(): DOMRect | undefined {
  // The chart's own frame: its picture may be mid-gesture, shifted and scaled.
  return (stage?.querySelector(".chart") ?? stage)?.getBoundingClientRect();
}
function at(event: { clientX: number; clientY: number }): MapPoint {
  const area = box();
  if (!area?.width || !area.height) return { x: 0.5, y: 0.5 };
  return {
    x: (event.clientX - area.left) / area.width,
    y: (event.clientY - area.top) / area.height,
  };
}
function zoom(factor: number, anchor?: MapPoint): void {
  view = zoomViewport(view, factor, anchor);
}
const colors = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
  "var(--chart-7)",
  "var(--chart-8)",
];
function color(index: number | null): string {
  return (index === null ? undefined : colors[index % colors.length]) ?? "var(--text-faint)";
}
function pick(datum: Readonly<Record<string, unknown>>): void {
  const row = datum.__mash_row;
  if (typeof row === "number" && chats.has(row)) {
    selected = row;
    return;
  }
  // A group's name: bring its region into the frame.
  const area = box();
  const { region_x: x, display_y: y, display_r: r } = datum;
  if (
    !regions ||
    datum.display_depth !== 1 ||
    !area?.width ||
    typeof x !== "number" ||
    typeof y !== "number" ||
    typeof r !== "number"
  )
    return;
  view = fitViewport(
    { x: x / area.width, y: y / area.height },
    { x: r / area.width, y: r / area.height },
  );
}
function hovered(datum: Readonly<Record<string, unknown>> | null): void {
  const found = typeof datum?.__mash_row === "number" ? chats.get(datum.__mash_row) : undefined;
  hover = found ? { chat: found, x: pointer.x, y: pointer.y } : null;
}
function keys(event: KeyboardEvent): void {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const step = 0.15;
  const moves: Record<string, () => void> = {
    "+": () => zoom(1.5),
    "=": () => zoom(1.5),
    "-": () => zoom(1 / 1.5),
    0: () => {
      view = wholeMap;
    },
    ArrowLeft: () => {
      view = panViewport(view, step, 0);
    },
    ArrowRight: () => {
      view = panViewport(view, -step, 0);
    },
    ArrowUp: () => {
      view = panViewport(view, 0, step);
    },
    ArrowDown: () => {
      view = panViewport(view, 0, -step);
    },
  };
  const move = moves[event.key];
  if (!zoomable || !move) return;
  event.preventDefault();
  move();
}
function fill(): void {
  if (document.fullscreenElement) void document.exitFullscreen();
  else void frame?.requestFullscreen().catch(() => {});
}
function group(id: string): void {
  // A dialog opens on the page, which a full-screen map would cover.
  if (document.fullscreenElement) void document.exitFullscreen();
  ongroup?.(id);
}
const gestures = mapGestures({
  view: () => view,
  move: (next) => {
    hover = null;
    view = next;
  },
  at,
  size: () => box(),
  wheel: (event) => zoomable && (full || event.ctrlKey || event.metaKey),
  enabled: () => zoomable,
  hold: (pressed) => {
    held = pressed;
  },
  pointer: (event) => {
    const area = stage?.getBoundingClientRect();
    if (area) pointer = { x: event.clientX - area.left, y: event.clientY - area.top };
  },
});
</script>

<svelte:document onfullscreenchange={() => full = document.fullscreenElement === frame && frame !== undefined} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions (keys act on the map from any of its controls) -->
<div class="cluster-map" class:full role="group" aria-label={title} bind:this={frame} onkeydown={keys}>
  <div class="stage" class:zoomed={view.scale > 1} class:zoomable class:moving={shift !== "none"} style:--map-shift={shift} bind:this={stage} bind:clientWidth={width} bind:clientHeight={stageHeight} {@attach gestures}>
    {#if chart.rows.length === 0}
      <p class="none" style:min-height={`${height}px`}>No {unit}s to place on this map.</p>
    {:else if width > 0}
      <InsightChart {spec} kind="scatter" {title} {height} showLegend={false} {signals} onsignals={showing} onitem={pick} onhover={hovered} />
    {/if}
    {#if hover && hover.chat.row !== chat?.row}
      <div class="hover" class:left={hover.x > width * 0.6} style:left={`${hover.x}px`} style:top={`${hover.y}px`} aria-hidden="true"><strong>{hover.chat.title}</strong><span><i style:background={color(hover.chat.color)}></i>{hover.chat.label}</span></div>
    {/if}
    {#if zoomable && chart.rows.length}
      <div class="controls" role="group" aria-label="Map view" data-map-ui>
        <button class="btn sm icon" type="button" aria-label="Zoom out" disabled={view.scale <= 1} onclick={() => zoom(1 / 1.5)}><Icon icon={MinusIcon} size={14} /></button>
        <output aria-label="Zoom" aria-live="polite">{Math.round(view.scale * 100)}%</output>
        <button class="btn sm icon" type="button" aria-label="Zoom in" disabled={view.scale >= maxMapScale} onclick={() => zoom(1.5)}><Icon icon={PlusIcon} size={14} /></button>
        <button class="btn sm icon" type="button" aria-label="Show the whole map" disabled={sameViewport(view, wholeMap)} onclick={() => view = wholeMap}><Icon icon={ArrowCounterClockwiseIcon} size={14} /></button>
        {#if canFill}<button class="btn sm icon" type="button" aria-label={full ? "Leave full screen" : "Fill the screen"} aria-pressed={full} onclick={fill}><Icon icon={full ? CornersInIcon : CornersOutIcon} size={14} /></button>{/if}
      </div>
    {/if}
    {#if chat}
      <aside class="chat" aria-label={`Selected ${unit}`} data-map-ui>
        <div class="chat-head">{#if ongroup}<button class="group" type="button" onclick={() => group(chat.group)}><i style:background={color(chat.color)}></i><span>{chat.label}</span></button>{:else}<span class="group"><i style:background={color(chat.color)}></i><span>{chat.label}</span></span>{/if}<button class="btn sm icon" type="button" aria-label="Clear the selection" onclick={() => selected = null}><Icon icon={XIcon} size={14} /></button></div>
        <strong>{chat.title}</strong>
        {#if chat.project || chat.updated !== null || chat.turn}<p>{[chat.project?.split("/").filter(Boolean).at(-1), chat.updated === null ? null : new Date(chat.updated).toLocaleDateString(), chat.turn ? `Turn ${chat.turn}` : null].filter(Boolean).join(" · ")}</p>{/if}
        <div class="chat-acts"><a class="btn sm p" href={chat.href}>Open {unit}<Icon icon={ArrowSquareOutIcon} size={14} state="strong" /></a>{#if ongroup}<button class="btn sm" type="button" onclick={() => group(chat.group)}>View group</button>{/if}</div>
      </aside>
    {/if}
  </div>
  {#if zoomable && chart.rows.length}<p class="hint">Pinch or hold Ctrl and scroll to zoom, drag to move, or use the buttons and the + − 0 and arrow keys. Select a point for its {unit}{regions ? ", or a group's name to zoom into it" : ""}.</p>{/if}
</div>

<style>
  .cluster-map { margin: 0; min-width: 0; }
  .cluster-map.full { display: flex; flex-direction: column; height: 100%; padding: 12px; background: var(--surface-page); }
  .cluster-map.full .stage { flex: 1; min-height: 0; }
  .stage { position: relative; min-width: 0; overflow: hidden; border-radius: var(--radius-7); background: var(--surface-well); user-select: none; -webkit-user-select: none; touch-action: pan-y; }
  .stage.zoomed { touch-action: none; cursor: grab; }
  .stage.zoomed:active { cursor: grabbing; }
  .stage :global(.chart svg) { transform: var(--map-shift); transform-origin: 0 0; }
  .stage.moving :global(.chart svg) { will-change: transform; }
  .stage.zoomable :global(svg [role="graphics-symbol"]), .stage.zoomable :global(svg .group_labels text) { cursor: pointer; }
  .none { display: grid; place-items: center; margin: 0; color: var(--text-muted); font-size: 13px; }
  .controls { position: absolute; top: 10px; right: 10px; display: flex; align-items: center; gap: 4px; padding: 4px; border: var(--border-outline); border-radius: var(--radius-5); background: var(--surface-raised); box-shadow: var(--shadow-float); }
  output { min-width: 44px; text-align: center; font-size: 12px; font-variant-numeric: tabular-nums; color: var(--text-muted); }
  .hover { position: absolute; z-index: 1; display: grid; gap: 4px; max-width: min(280px, 70%); padding: 8px 10px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); box-shadow: var(--shadow-float); font-size: 12px; pointer-events: none; transform: translate(12px, 12px); }
  .hover.left { transform: translate(calc(-100% - 12px), 12px); }
  .hover strong { color: var(--text-strong); font-weight: var(--weight-label); overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  .hover span, .group { display: flex; align-items: center; gap: 7px; min-width: 0; color: var(--text-muted); font-size: 12px; }
  i { flex-shrink: 0; width: 8px; height: 8px; border-radius: var(--radius-round); }
  .chat { position: absolute; left: 10px; bottom: 10px; display: grid; gap: 8px; width: min(340px, calc(100% - 20px)); padding: 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-raised); box-shadow: var(--shadow-float); user-select: text; -webkit-user-select: text; }
  .chat-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .group { padding: 0; border: 0; background: none; font: inherit; font-size: 12px; text-align: left; }
  button.group { cursor: pointer; }
  .group span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  button.group:hover { color: var(--text-strong); }
  .chat > strong { color: var(--text-strong); font-size: 14px; line-height: 1.4; overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; overflow-wrap: anywhere; }
  .chat p { margin: 0; color: var(--text-muted); font-size: 12px; overflow-wrap: anywhere; }
  .chat-acts { display: flex; flex-wrap: wrap; gap: 6px; }
  .chat-acts a { text-decoration: none; }
  .hint { margin: 10px 0 0; color: var(--text-muted); font-size: 12px; line-height: 1.6; }
</style>
