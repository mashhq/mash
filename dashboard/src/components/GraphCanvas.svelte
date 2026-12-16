<script lang="ts">
import Graph from "graphology";
import Sigma from "sigma";
import { onMount } from "svelte";
import { kindRole, nodeTitle } from "../lib/graph";
import { type Shown } from "../lib/graphShown";

// The explorer's drawing: Sigma on WebGL over a Graphology graph. Colours
// are the theme's roles, read from the page and written as values Sigma
// understands. Labels thin out as the reader zooms out (Sigma draws only as
// many as fit per cell, largest first); the selected node and its
// neighbours stay bright and labelled, and the rest dims. A tap or a click
// selects; the drawing is hidden from assistive technology, which reads the
// side panel's list of the same links instead.
let {
  shown,
  selected = null,
  onselect,
  label = "Graph of links",
}: {
  shown: Shown;
  selected?: string | null;
  onselect: (id: string | null) => void;
  label?: string;
} = $props();

let host: HTMLDivElement;
let failed = $state(false);
let sigma: Sigma | undefined;
const graph = new Graph({ multi: true });

/**
 * A theme role as a colour Sigma draws. A role may be any CSS colour
 * (`color-mix`, `oklch`, a translucent line), and WebGL draws without
 * blending into the page, so each is painted over the drawing's own ground
 * on a one-pixel canvas and read back as the opaque colour it shows there.
 */
function roles(element: Element): (name: string) => string {
  const styles = getComputedStyle(element);
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const context = canvas.getContext("2d", { willReadFrequently: true });
  const seen = new Map<string, string>();
  return (name: string) => {
    const known = seen.get(name);
    if (known !== undefined) return known;
    const value = styles.getPropertyValue(name).trim();
    if (!context || !value) return value;
    context.fillStyle = styles.getPropertyValue("--surface-well").trim();
    context.fillRect(0, 0, 1, 1);
    context.fillStyle = value;
    context.fillRect(0, 0, 1, 1);
    const pixel = [...context.getImageData(0, 0, 1, 1).data];
    const color = `#${pixel.map((byte) => byte.toString(16).padStart(2, "0")).join("")}`;
    seen.set(name, color);
    return color;
  };
}

let role: (name: string) => string = () => "";

function size(chats: number | null, expanded: boolean): number {
  return 4 + Math.min(9, Math.sqrt(chats ?? 1) * 1.4) + (expanded ? 2 : 0);
}

function draw(): void {
  graph.clear();
  for (const [id, item] of shown.nodes) {
    const at = shown.places.get(id) ?? { x: 0, y: 0 };
    graph.addNode(id, {
      x: at.x,
      y: at.y,
      size: size(item.chats, shown.expanded.has(id)),
      label: nodeTitle(item, 28),
      color: role(kindRole[item.ref.kind]),
    });
  }
  for (const edge of shown.edges.values())
    if (graph.hasNode(edge.from) && graph.hasNode(edge.to))
      graph.addEdgeWithKey(edge.id, edge.from, edge.to, { size: 1, color: role("--line-strong") });
  sigma?.refresh();
}

function neighbours(id: string | null): Set<string> {
  if (!id || !graph.hasNode(id)) return new Set();
  return new Set([id, ...graph.neighbors(id)]);
}

onMount(() => {
  role = roles(host);
  try {
    sigma = new Sigma(graph, host, {
      labelFont: getComputedStyle(host).getPropertyValue("--type-sans").trim() || "sans-serif",
      labelSize: 12,
      labelWeight: "500",
      labelColor: { color: role("--text-body") },
      labelDensity: 0.25,
      labelGridCellSize: 80,
      labelRenderedSizeThreshold: 7,
      defaultEdgeColor: role("--line-strong"),
      zIndex: true,
      stagePadding: 64,
      hideEdgesOnMove: false,
      renderEdgeLabels: false,
      allowInvalidContainer: true,
      // A hovered node's name on a raised surface of the theme, not Sigma's white box.
      defaultDrawNodeHover: (context, data, settings) => {
        if (!data.label) return;
        const size = settings.labelSize;
        context.font = `${settings.labelWeight} ${size}px ${settings.labelFont}`;
        const width = context.measureText(data.label).width;
        const x = data.x + data.size + 4;
        context.fillStyle = role("--surface-raised");
        context.beginPath();
        context.roundRect(x - 4, data.y - size / 2 - 4, width + 8, size + 8, 4);
        context.fill();
        context.fillStyle = role("--text-strong");
        context.fillText(data.label, x, data.y + size / 3);
      },
      nodeReducer: (id, data) => {
        const near = neighbours(selected);
        if (!selected) return data;
        if (id === selected) return { ...data, forceLabel: true, size: data.size + 2, zIndex: 2 };
        if (near.has(id)) return { ...data, forceLabel: true, zIndex: 1 };
        return { ...data, color: role("--line-divider"), label: "", zIndex: 0 };
      },
      edgeReducer: (id, data) => {
        if (!selected) return data;
        const [from, to] = graph.extremities(id);
        return from === selected || to === selected
          ? { ...data, color: role("--text-faint"), size: 1.5 }
          : { ...data, hidden: true };
      },
    });
    sigma.on("clickNode", ({ node }) => onselect(node));
    sigma.on("clickStage", () => onselect(null));
  } catch {
    // No WebGL: the side panel still lists every link.
    failed = true;
  }
  draw();
  return () => sigma?.kill();
});

$effect(() => {
  void shown;
  if (sigma || failed) draw();
});
$effect(() => {
  void selected;
  sigma?.refresh({ skipIndexation: true });
});
</script>

<div class="gc" aria-label={label}>
  <div class="gc-draw" bind:this={host} aria-hidden="true"></div>
  {#if failed}<p class="gc-none">This browser cannot draw the graph. Its links are listed beside it.</p>{/if}
</div>

<style>
  .gc {
    position: relative;
    width: 100%;
    height: 100%;
    min-height: 280px;
    border: var(--border-outline);
    border-radius: var(--radius-box);
    background: var(--surface-well);
    overflow: hidden;
  }
  .gc-draw {
    position: absolute;
    inset: 0;
  }
  .gc-none {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    margin: 0;
    padding: 24px;
    color: var(--text-muted);
    font-size: 13px;
    text-align: center;
  }
</style>
