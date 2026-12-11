<script lang="ts">
import ArrowCounterClockwiseIcon from "phosphor-svelte/lib/ArrowCounterClockwiseIcon";
import CornersInIcon from "phosphor-svelte/lib/CornersInIcon";
import CornersOutIcon from "phosphor-svelte/lib/CornersOutIcon";
import HandIcon from "phosphor-svelte/lib/HandIcon";
import MinusIcon from "phosphor-svelte/lib/MinusIcon";
import PlusIcon from "phosphor-svelte/lib/PlusIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import type { MapChat } from "../lib/clusterMap";
import {
  blendCamera,
  clampCamera,
  fitCamera,
  frameMove,
  framePlace,
  type MapCamera,
  maxMapScale,
  panCamera,
  sameCamera,
  toScreen,
  wholeMap,
  zoomCamera,
} from "../lib/mapCamera";
import { mapGestures } from "../lib/mapGestures";
import { type Box, drawnSize, groupBox, type MapLayout, placeLabels } from "../lib/mapLayout";
import { pointGrid, pointNear } from "../lib/mapPick";
import { canDrawMap, createMapRenderer, type MapRenderer } from "../lib/mapRender";
import { chartLayout, mapSvg } from "../lib/mapSvg";
import type { ThemeChart } from "../lib/themeTypes";
import MapChatCard from "./MapChatCard.svelte";

// The map of related chats, as a place to explore: the whole picture first,
// then closer, down to one chat that opens in the dashboard. deck.gl draws
// the points and the group names that fit, so moving the map is as smooth as
// the screen; the selection and the chat's card are drawn over it from the
// same camera. Zooming moves the points apart and grows them only a little.
let {
  chart,
  chats,
  unit = "chat",
  title = "Related chats",
  selected = $bindable(null),
  ongroup,
  touch = typeof navigator !== "undefined" && navigator.maxTouchPoints > 0,
  still: forceStill = false,
}: {
  /** The presented `groups` or `map` chart of a cluster result. */
  chart: ThemeChart;
  /** What each plotted row is (`mapChats`), by row identity. */
  chats: ReadonlyMap<number, MapChat>;
  unit?: "chat" | "turn";
  title?: string;
  /** The row identity of the selected point. */
  selected?: number | null;
  /** Show everything in a group (a group ID, or "ungrouped"); without it a group is only named. */
  ongroup?: ((group: string) => void) | null | undefined;
  /** Whether the reader has a touchscreen; read from the browser unless given. */
  touch?: boolean;
  /** Draw a still picture, as a browser without WebGL gets. */
  still?: boolean;
} = $props();

let frame = $state<HTMLElement>();
let stage = $state<HTMLDivElement>();
let canvas = $state<HTMLCanvasElement>();
let width = $state(0);
let stageHeight = $state(0);
let full = $state(false);
let held = $state(false);
let exploring = $state(false);
let notice = $state<string | null>(null);
let controlsWidth = $state(0);
let cardWidth = $state(0);
let cardHeight = $state(0);
// Without WebGL the map is a still picture, drawn as SVG.
let still = $state(untrack(() => forceStill) || typeof document === "undefined" || !canDrawMap());
let renderer = $state.raw<MapRenderer | null>(null);
let layout = $state.raw<MapLayout | null>(null);
let camera = $state.raw<MapCamera>(wholeMap);
let hover = $state.raw<{ index: number; x: number; y: number } | null>(null);
const canFill = typeof document !== "undefined" && document.fullscreenEnabled;
// A phone or a tablet, whose reader has no wheel or Ctrl key to hand.
const coarse = typeof matchMedia !== "undefined" && matchMedia("(pointer: coarse)").matches;
const zoomKey =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘" : "Ctrl";

const chat = $derived(selected === null ? null : (chats.get(selected) ?? null));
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
const size = $derived({ width, height });
const sized = $derived(width > 0);

$effect(() => {
  const target = canvas;
  const host = stage;
  if (!target || !host || still || !sized) return;
  let disposed = false;
  let made: MapRenderer | undefined;
  createMapRenderer(
    target,
    host,
    untrack(() => size),
  ).then(
    (created) => {
      if (disposed) created.destroy();
      else {
        made = created;
        renderer = created;
      }
    },
    () => {
      if (!disposed) still = true;
    },
  );
  return () => {
    disposed = true;
    made?.destroy();
    renderer = null;
  };
});

$effect(() => {
  const target = renderer;
  const picture = still;
  const shown = chart;
  const known = chats;
  const area = size;
  if ((!target && !picture) || !area.width || shown.rows.length === 0) return;
  let cancelled = false;
  // A first picture at once; a resize redraws when it settles.
  const timer = setTimeout(
    async () => {
      try {
        const next = chartLayout(shown, known, area);
        if (cancelled || !next) return;
        await target?.draw(
          next,
          area,
          untrack(() => camera),
        );
        if (!cancelled) layout = next;
      } catch {
        if (!cancelled) still = true;
      }
    },
    untrack(() => layout) ? 120 : 0,
  );
  return () => {
    cancelled = true;
    clearTimeout(timer);
  };
});

$effect(() => {
  renderer?.look(camera, size, labels);
});

let animation = 0;
let gliding = $state(false);
// Where a glide is heading: a second press steps on from there.
let heading: MapCamera | null = null;
function base(): MapCamera {
  return heading ?? camera;
}
const reduceMotion =
  typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;
/** Glide to a view: the buttons, the keys and a group's name. */
function moveTo(target: MapCamera): void {
  cancelAnimationFrame(animation);
  const goal = clampCamera(target);
  const from = camera;
  heading = null;
  if (reduceMotion || sameCamera(from, goal)) {
    camera = goal;
    return;
  }
  const start = performance.now();
  gliding = true;
  heading = goal;
  const step = (now: number): void => {
    const t = Math.min(1, (now - start) / 260);
    camera = t >= 1 ? goal : blendCamera(from, goal, 1 - (1 - t) ** 3);
    if (t < 1) animation = requestAnimationFrame(step);
    else {
      gliding = false;
      heading = null;
    }
  };
  animation = requestAnimationFrame(step);
}
/** Follow a gesture exactly. */
function jump(next: MapCamera): void {
  cancelAnimationFrame(animation);
  gliding = false;
  heading = null;
  hover = null;
  camera = next;
}

let noticeTimer: ReturnType<typeof setTimeout> | undefined;
function tell(text: string): void {
  notice = text;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => {
    notice = null;
  }, 1600);
}

const gestures = mapGestures({
  pan: (dx, dy) => jump(panCamera(camera, frameMove(size, dx, dy))),
  zoom: (factor, x, y) => jump(zoomCamera(camera, factor, framePlace(size, x, y))),
  wheelZooms: () => full,
  exploring: () => exploring,
  hint: (kind) =>
    tell(kind === "wheel" ? `${zoomKey} + scroll to zoom` : "Use two fingers to move the map"),
  hold: (pressed) => {
    held = pressed;
  },
});

// Names keep clear of the controls and the chat's card drawn over the map.
const avoid = $derived<Box[]>([
  { left: width - controlsWidth - 16, top: 0, right: width, bottom: 52 },
  ...(chat
    ? [{ left: 0, top: height - cardHeight - 16, right: cardWidth + 16, bottom: height }]
    : []),
]);
// The group names that fit, larger groups first; deck.gl draws them, and each
// is also a button a keyboard reaches, seen only when focused.
const labels = $derived(
  layout && renderer ? placeLabels(layout.labels, camera, size, renderer.measure, avoid) : [],
);
const index = $derived(new Map(layout?.rows.map((row, at) => [row, at]) ?? []));
const grid = $derived(layout ? pointGrid(layout) : null);
/** The point drawn nearest a place on the frame, within `reach` px; the still picture marks its own. */
function pointAt(x: number, y: number, reach: number): number | null {
  return layout && grid && !still ? pointNear(grid, layout, camera, size, x, y, reach) : null;
}
function marker(at: number | undefined, extra: number) {
  if (!layout || at === undefined) return null;
  const place = toScreen(camera, size, layout.u[at] ?? 0, layout.v[at] ?? 0);
  return { ...place, size: drawnSize(layout, at, camera) + extra };
}
const ring = $derived(selected === null ? null : marker(index.get(selected), 9));
const hovered = $derived(hover && layout ? chats.get(layout.rows[hover.index] ?? -1) : undefined);
const hoverRing = $derived(hover && hovered?.row !== selected ? marker(hover.index, 5) : null);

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

let lastTouch = 0;
// Where the last press began: a click reports whole pixels, the press exact ones.
let pressed: { x: number; y: number } | null = null;
/** How far from a point's middle a mouse still selects it, in px; a finger reaches further. */
const mouseReach = 8;
function local(event: { clientX: number; clientY: number }): { x: number; y: number } {
  const area = stage?.getBoundingClientRect();
  return { x: event.clientX - (area?.left ?? 0), y: event.clientY - (area?.top ?? 0) };
}
// A group's name is a button for the keyboard; a pointer reaches names and
// points alike here, so a name drawn over points never takes a tap meant for
// one (phones move a tap onto a nearby button).
function tap(event: MouseEvent): void {
  if (!layout || (event.target instanceof Element && event.target.closest("[data-map-ui]"))) return;
  if (still) {
    const row = Number(
      event.target instanceof Element
        ? event.target.closest("[data-row]")?.getAttribute("data-row")
        : NaN,
    );
    if (chats.has(row)) selected = row;
    return;
  }
  const finger =
    (event instanceof PointerEvent && event.pointerType === "touch") ||
    performance.now() - lastTouch < 800;
  const clicked = local(event);
  const at =
    pressed && Math.hypot(pressed.x - clicked.x, pressed.y - clicked.y) < 2 ? pressed : clicked;
  const found = pointAt(at.x, at.y, finger ? 22 : mouseReach);
  const row = found === null ? undefined : layout.rows[found];
  if (row !== undefined && chats.has(row)) {
    selected = row;
    return;
  }
  const named = renderer?.groupAt(at.x, at.y);
  if (named) showGroup(named);
}
let hoverFrame = 0;
function track(event: PointerEvent): void {
  if (event.pointerType !== "mouse" || held || !layout) return;
  const at = local(event);
  cancelAnimationFrame(hoverFrame);
  hoverFrame = requestAnimationFrame(() => {
    const found = pointAt(at.x, at.y, mouseReach);
    hover = found === null ? null : { index: found, ...at };
  });
}
function showGroup(group: string): void {
  const box = layout ? groupBox(layout, chats, group) : null;
  // The group's name stays in the frame with its chats.
  const name = layout?.labels.find((label) => label.group === group);
  if (!box) return;
  moveTo(
    fitCamera(
      name
        ? {
            left: Math.min(box.left, name.u),
            right: Math.max(box.right, name.u),
            bottom: Math.min(box.bottom, name.v - 0.04),
            top: Math.max(box.top, name.v),
          }
        : box,
      0.75,
    ),
  );
}
/** Draw the still picture of the whole map. */
function picture(shown: MapLayout, area: { width: number; height: number }) {
  return (node: HTMLElement) => {
    node.replaceChildren(mapSvg(shown, area, node, chats, title));
  };
}
function keys(event: KeyboardEvent): void {
  if (event.ctrlKey || event.metaKey || event.altKey || still) return;
  const step = 0.3;
  const moves: Record<string, () => MapCamera> = {
    "+": () => zoomCamera(base(), 1.6),
    "=": () => zoomCamera(base(), 1.6),
    "-": () => zoomCamera(base(), 1 / 1.6),
    0: () => wholeMap,
    ArrowLeft: () => panCamera(base(), { x: step, y: 0 }),
    ArrowRight: () => panCamera(base(), { x: -step, y: 0 }),
    ArrowUp: () => panCamera(base(), { x: 0, y: -step }),
    ArrowDown: () => panCamera(base(), { x: 0, y: step }),
  };
  const move = moves[event.key];
  if (!move || !layout) return;
  event.preventDefault();
  moveTo(move());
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
</script>

<svelte:document onfullscreenchange={() => full = document.fullscreenElement === frame && frame !== undefined} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events (keys act on the map from any of its controls; points are chosen with a pointer, and every chat is listed with its group) -->
<div class="cluster-map" class:full role="group" aria-label={title} bind:this={frame} onkeydown={keys}>
  <div class="stage" class:exploring class:still class:moving={held} class:pointing={hover !== null} style:height={full ? undefined : `${height}px`} data-map-ready={layout && !still ? "" : undefined} data-points={layout?.rows.length} data-scale={camera.scale.toFixed(2)} data-gliding={gliding ? "" : undefined} bind:this={stage} bind:clientWidth={width} bind:clientHeight={stageHeight} {@attach !still && chart.rows.length > 0 && gestures} onclick={tap} onpointermove={track} onpointerdown={(event) => pressed = local(event)} onpointerleave={() => hover = null} ontouchstart={() => lastTouch = performance.now()}>
    {#if chart.rows.length === 0}
      <p class="none">No {unit}s to place on this map.</p>
    {:else if still}
      {#if layout}<div class="picture" {@attach picture(layout, size)}></div>{/if}
    {:else}
      <canvas class="points" bind:this={canvas} aria-hidden="true"></canvas>
      {#if ring}<span class="ring" style:left={`${ring.x}px`} style:top={`${ring.y}px`} style:width={`${ring.size}px`} style:height={`${ring.size}px`} aria-hidden="true"></span>{/if}
      {#if hoverRing}<span class="ring soft" style:left={`${hoverRing.x}px`} style:top={`${hoverRing.y}px`} style:width={`${hoverRing.size}px`} style:height={`${hoverRing.size}px`} aria-hidden="true"></span>{/if}
      {#each labels as placed (placed.label.group)}
        <button class="label" class:small={placed.small} type="button" style:left={`${placed.x}px`} style:top={`${placed.y}px`} style:color={color(placed.label.color)} aria-label={`Zoom into ${placed.label.text}`} onclick={(event) => { event.stopPropagation(); showGroup(placed.label.group); }}>{placed.label.text}</button>
      {/each}
    {/if}
    {#if hover && hovered && hovered.row !== chat?.row}
      <div class="hover" class:left={hover.x > width * 0.6} style:left={`${hover.x}px`} style:top={`${hover.y}px`} aria-hidden="true"><strong>{hovered.title}</strong><span><i style:background={color(hovered.color)}></i>{hovered.label}</span></div>
    {/if}
    {#if notice}<p class="notice" role="status">{notice}</p>{/if}
    {#if !still && chart.rows.length}
      <div class="controls" role="group" aria-label="Map view" data-map-ui bind:clientWidth={controlsWidth}>
        {#if touch}<button class="btn sm explore" class:p={exploring} type="button" aria-pressed={exploring} onclick={() => exploring = !exploring}><Icon icon={HandIcon} size={14} state={exploring ? "on" : "rest"} />{exploring ? "Done" : "Tap to explore"}</button>{/if}
        <button class="btn sm icon" type="button" aria-label="Zoom out" disabled={camera.scale <= 1} onclick={() => moveTo(zoomCamera(base(), 1 / 1.6))}><Icon icon={MinusIcon} size={14} /></button>
        <output aria-label="Zoom" aria-live="polite">{Math.round(camera.scale * 100)}%</output>
        <button class="btn sm icon" type="button" aria-label="Zoom in" disabled={camera.scale >= maxMapScale} onclick={() => moveTo(zoomCamera(base(), 1.6))}><Icon icon={PlusIcon} size={14} /></button>
        <button class="btn sm icon" type="button" aria-label="Show the whole map" disabled={sameCamera(camera, wholeMap)} onclick={() => moveTo(wholeMap)}><Icon icon={ArrowCounterClockwiseIcon} size={14} /></button>
        {#if canFill}<button class="btn sm icon" type="button" aria-label={full ? "Leave full screen" : "Fill the screen"} aria-pressed={full} onclick={fill}><Icon icon={full ? CornersInIcon : CornersOutIcon} size={14} /></button>{/if}
      </div>
    {/if}
    {#if chat}
      <MapChatCard {chat} {unit} color={color(chat.color)} ongroup={ongroup ? group : null} onclear={() => selected = null} bind:width={cardWidth} bind:height={cardHeight} />
    {/if}
  </div>
  {#if chart.rows.length}<p class="hint">{#if still}Select a point for its {unit}.{:else if coarse}Use two fingers to move and zoom, or Tap to explore. Select a point for its {unit}, or a group's name to zoom into it.{:else}Drag to move; hold {zoomKey} and scroll, or pinch, to zoom. Select a point for its {unit}, or a group's name to zoom into it. The + − 0 and arrow keys work too.{/if}</p>{/if}
</div>

<style>
  .cluster-map { margin: 0; min-width: 0; }
  .cluster-map.full { display: flex; flex-direction: column; height: 100%; padding: 12px; background: var(--surface-page); }
  .cluster-map.full .stage { flex: 1; min-height: 0; }
  .stage { position: relative; min-width: 0; overflow: hidden; border-radius: var(--radius-7); background: var(--surface-well); user-select: none; -webkit-user-select: none; touch-action: pan-x pan-y; cursor: grab; }
  .stage.moving { cursor: grabbing; }
  .stage.pointing { cursor: pointer; }
  .stage.exploring { touch-action: none; box-shadow: inset 0 0 0 2px var(--focus); }
  .stage.still { cursor: default; touch-action: auto; }
  .picture :global(svg) { display: block; }
  .picture :global(circle) { cursor: pointer; }
  .points { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
  .none { display: grid; place-items: center; height: 100%; margin: 0; color: var(--text-muted); font-size: 13px; }
  .ring { position: absolute; border: 2px solid var(--text-strong); border-radius: var(--radius-round); transform: translate(-50%, -50%); pointer-events: none; }
  .ring.soft { border-width: 1.5px; opacity: 0.6; }
  .label { position: absolute; max-width: min(200px, 42%); padding: 0 3px; border: 0; border-radius: var(--radius-3); background: var(--surface-well); font: inherit; font-size: 13px; font-weight: var(--weight-label); line-height: 18px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; transform: translate(-50%, -50%); pointer-events: none; opacity: 0; }
  .label.small { font-size: 11px; line-height: 15px; }
  .label:focus-visible { opacity: 1; z-index: 1; }
  .controls { position: absolute; top: 10px; right: 10px; display: flex; align-items: center; gap: 4px; padding: 4px; border: var(--border-outline); border-radius: var(--radius-5); background: var(--surface-raised); box-shadow: var(--shadow-float); }
  .explore { gap: 6px; }
  output { min-width: 44px; text-align: center; font-size: 12px; font-variant-numeric: tabular-nums; color: var(--text-muted); }
  .notice { position: absolute; left: 50%; bottom: 16px; margin: 0; padding: 6px 12px; border: var(--border-outline); border-radius: var(--radius-round); background: var(--surface-raised); box-shadow: var(--shadow-float); color: var(--text-strong); font-size: 12.5px; white-space: nowrap; transform: translateX(-50%); pointer-events: none; }
  .hover { position: absolute; z-index: 1; display: grid; gap: 4px; max-width: min(280px, 70%); padding: 8px 10px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); box-shadow: var(--shadow-float); font-size: 12px; pointer-events: none; transform: translate(12px, 12px); }
  .hover.left { transform: translate(calc(-100% - 12px), 12px); }
  .hover strong { color: var(--text-strong); font-weight: var(--weight-label); overflow: hidden; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow-wrap: anywhere; }
  .hover span { display: flex; align-items: center; gap: 7px; min-width: 0; color: var(--text-muted); font-size: 12px; }
  i { flex-shrink: 0; width: 8px; height: 8px; border-radius: var(--radius-round); }
  .hint { margin: 10px 0 0; color: var(--text-muted); font-size: 12px; line-height: 1.6; }
  @media (max-width: 480px) { output { display: none; } }
</style>
