<script lang="ts">
import Graph from "graphology";
import Sigma from "sigma";
import { onMount } from "svelte";
import { agentInfo, isAgent, paintMark } from "../lib/agents";
import { nodeTitle } from "../lib/graph";
import { type Shown } from "../lib/graphShown";

// The explorer's drawing: Sigma on WebGL over a Graphology graph. Colours
// are the theme's roles, read from the page and written as values Sigma
// understands. A layer above the canvas draws the product's agent tiles
// and labels at the node and edge positions calculated by Sigma. A tap or a click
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
let labels: HTMLDivElement;
let failed = $state(false);
let sigma: Sigma | undefined;
const graph = new Graph({ multi: true });
const nodeLabels = new Map<string, HTMLSpanElement>();
const edgeLabels = new Map<string, HTMLSpanElement>();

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
    context.fillStyle = styles.getPropertyValue("--bg-field").trim();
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

function draw(): void {
  graph.clear();
  labels.replaceChildren();
  nodeLabels.clear();
  edgeLabels.clear();
  for (const [id, item] of shown.nodes) {
    const at = shown.places.get(id) ?? { x: 0, y: 0 };
    const agent =
      item.ref.kind === "chat" && item.detail && isAgent(item.detail) ? item.detail : null;
    graph.addNode(id, {
      x: at.x,
      y: at.y,
      size: agent ? 10 : 13,
    });
    const node = document.createElement("span");
    node.className = agent ? "gc-node" : "gc-node gc-pill";
    if (agent) {
      const tile = document.createElement("span");
      paintMark(tile, agentInfo(agent));
      node.append(tile);
    }
    const title = document.createElement("span");
    title.className = "gc-title";
    title.textContent = nodeTitle(item, 28);
    node.append(title);
    nodeLabels.set(id, node);
    labels.append(node);
  }
  for (const edge of shown.edges.values()) {
    if (!graph.hasNode(edge.from) || !graph.hasNode(edge.to)) continue;
    graph.addEdgeWithKey(edge.id, edge.from, edge.to, { size: 1.5 });
    const label = document.createElement("span");
    label.className = "gc-relation";
    label.textContent = edge.relation.replaceAll("_", " ");
    edgeLabels.set(edge.id, label);
    labels.append(label);
  }
  sigma?.refresh();
}

function positionLabels(renderer: Sigma): void {
  const positions = new Map<string, { x: number; y: number }>();
  for (const [id, label] of nodeLabels) {
    const node = renderer.getNodeDisplayData(id);
    if (!node) continue;
    const at = renderer.framedGraphToViewport(node);
    positions.set(id, at);
    label.style.transform = `translate(${at.x}px, ${at.y}px) translate(-50%, -50%)`;
    label.classList.toggle("gc-focus", id === selected);
  }
  for (const [id, label] of edgeLabels) {
    const [from, to] = graph.extremities(id);
    const start = positions.get(from);
    const end = positions.get(to);
    if (!start || !end) continue;
    label.style.transform = `translate(${(start.x + end.x) / 2}px, ${(start.y + end.y) / 2}px) translate(-50%, -50%)`;
  }
}

onMount(() => {
  role = roles(host);
  try {
    const renderer = new Sigma(graph, host, {
      defaultEdgeColor: role("--graph-divider"),
      zIndex: true,
      stagePadding: 64,
      hideEdgesOnMove: false,
      renderLabels: false,
      renderEdgeLabels: false,
      allowInvalidContainer: true,
      itemSizesReference: "screen",
      zoomToSizeRatioFunction: () => 1,
      nodeReducer: (id, data) => (id === selected ? { ...data, size: 22, zIndex: 1 } : data),
    });
    sigma = renderer;
    renderer.on("afterRender", () => positionLabels(renderer));
    renderer.on("clickNode", ({ node }) => onselect(node));
    renderer.on("clickStage", () => onselect(null));
  } catch {
    // No WebGL: the side panel still lists every link.
    failed = true;
  }
  if (sigma) draw();
  return () => sigma?.kill();
});

$effect(() => {
  void shown;
  if (sigma) draw();
});
$effect(() => {
  void selected;
  sigma?.refresh({ skipIndexation: true });
});
</script>

<div class="gc" aria-label={label}>
  <div class="gc-draw" bind:this={host} aria-hidden="true"></div>
  <div class="gc-labels" bind:this={labels} aria-hidden="true"></div>
  {#if failed}<p class="gc-none">This browser cannot draw the graph. Its links are listed beside it.</p>{/if}
</div>

<style>
  .gc {
    position: relative;
    width: 100%;
    height: 100%;
    min-height: 280px;
    background: var(--bg-field);
    overflow: hidden;
  }
  .gc-draw,
  .gc-labels {
    position: absolute;
    inset: 0;
  }
  .gc-draw :global(.sigma-nodes),
  .gc-draw :global(.sigma-hoverNodes) {
    opacity: 0;
  }
  .gc-labels {
    pointer-events: none;
  }
  .gc-labels :global(.gc-node),
  .gc-labels :global(.gc-relation) {
    position: absolute;
    inset: 0 auto auto 0;
    white-space: nowrap;
  }
  .gc-labels :global(.gc-node) {
    z-index: 1;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    color: var(--text-body);
    font: var(--type-list-sm);
  }
  .gc-labels :global(.gc-node .mark) {
    box-shadow: none;
  }
  .gc-labels :global(.gc-node:not(.gc-pill) .gc-title) {
    position: absolute;
    inset: calc(100% + 4px) auto auto 50%;
    transform: translateX(-50%);
  }
  .gc-labels :global(.gc-pill) {
    width: auto;
    height: 26px;
    padding-inline: 8px;
    border-radius: var(--radius-pill);
    background: var(--bg-selected);
  }
  .gc-labels :global(.gc-focus) {
    z-index: 2;
    box-shadow: inset 0 0 0 2px var(--brand-red);
    background: var(--bg-selected);
    font: var(--type-list-strong);
  }
  .gc-labels :global(.gc-focus:not(.gc-pill)) {
    width: 44px;
    height: 44px;
    border-radius: var(--radius-focus);
  }
  .gc-labels :global(.gc-focus .mark) {
    width: 32px;
    height: 32px;
  }
  .gc-labels :global(.gc-focus .mark svg) {
    width: 20px;
    height: 20px;
  }
  .gc-labels :global(.gc-relation) {
    padding-inline: 4px;
    background: var(--bg-field);
    color: var(--text-faint);
    font: var(--type-group);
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
