<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import CalendarBlankIcon from "phosphor-svelte/lib/CalendarBlankIcon";
import FolderIcon from "phosphor-svelte/lib/FolderIcon";
import FunnelIcon from "phosphor-svelte/lib/FunnelIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import RobotIcon from "phosphor-svelte/lib/RobotIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo } from "../lib/agents";
import {
  coverageNote,
  type Filters,
  find,
  focusOf,
  type GraphNode,
  graphHref,
  kindNames,
  kindRole,
  type NodeKind,
  type NodeRef,
  neighbourhood,
  nodeId,
  nodeKinds,
  nodeLine,
  nodeTitle,
  noFilters,
} from "../lib/graph";
import { graphIcons } from "../lib/graphIcons";
import { settle } from "../lib/graphLayout";
import { merge, nothingShown, remove, type Shown } from "../lib/graphShown";
import { navigate } from "../lib/navigation";
import { stableRead } from "../lib/queries";
import { createScoped } from "../lib/scoped.svelte";
import EmptyState from "./EmptyState.svelte";
import FilterMenu from "./FilterMenu.svelte";
import GraphCanvas from "./GraphCanvas.svelte";
import GraphPanel from "./GraphPanel.svelte";

// The graph explorer: the links Mash already stores, grown from one thing
// one hop at a time. It starts from a search, or from the node a page sent
// it from ("Explore links"); each expansion reads a capped neighbourhood
// from the service, so the whole graph is never fetched. Quiet by default:
// chapters are hidden until asked for, the selected node's neighbourhood is
// bright and the rest dims, and the side panel lists the same links in
// words, with the message each rests on.
let { params }: { params: string } = $props();

const client = useQueryClient();
const catalogue = createScoped();
const root = $derived(focusOf(params));
let filters = $state<Filters>(noFilters);
let shown = $state<Shown>(nothingShown);
let selected = $state<string | null>(null);
let busy = $state(false);
let failure = $state<string | null>(null);
let text = $state("");
let typed = $state("");

const machine = $derived(catalogue.data?.scope.kind === "node" ? catalogue.data.scope.node : "");
const applied = $derived<Filters>({ ...filters, machine });
const node = $derived(selected ? (shown.nodes.get(selected) ?? null) : null);
const note = $derived(coverageNote(shown.coverage));

async function expand(focus: NodeRef, limit: number, fresh: boolean): Promise<void> {
  busy = true;
  failure = null;
  try {
    const found = await client.fetchQuery({
      ...stableRead,
      queryKey: ["graph", "neighbourhood", focus, applied, limit, fresh],
      queryFn: ({ signal }) => neighbourhood(focus, applied, limit, signal, fresh),
    });
    const before = fresh ? nothingShown : shown;
    const merged = merge(before, focus, found);
    const moving = new Set([...merged.nodes.keys()].filter((id) => !before.nodes.has(id)));
    if (fresh) moving.delete(nodeId(focus));
    shown = settle(merged, moving);
    selected = nodeId(focus);
  } catch (error) {
    failure = error instanceof Error ? error.message : "Mash could not read the links.";
  } finally {
    busy = false;
  }
}

// A new starting point, or new filters, draws the picture again from the start.
let started = "";
$effect(() => {
  const start = root;
  const key = JSON.stringify([start, applied]);
  if (!start || catalogue.data === undefined || key === started) return;
  started = key;
  void expand(start, 12, true);
});

const found = createQuery(() => ({
  ...stableRead,
  queryKey: ["graph", "find", typed, applied],
  queryFn: ({ signal }: { signal: AbortSignal }) => find(typed, applied, signal),
  enabled: typed.length >= 2,
}));
let timer: ReturnType<typeof setTimeout> | undefined;
function typing(value: string): void {
  text = value;
  clearTimeout(timer);
  timer = setTimeout(() => (typed = value.trim()), 250);
}
function start(item: GraphNode): void {
  text = "";
  typed = "";
  navigate(graphHref(item.ref));
}

function choose<K extends keyof Filters>(key: K, value: Filters[K]): void {
  filters = { ...filters, [key]: value };
}
function toggleKind(kind: string): void {
  const on = filters.kinds.includes(kind as NodeKind);
  choose(
    "kinds",
    on
      ? filters.kinds.filter((item) => item !== kind)
      : nodeKinds.filter((item) => item === kind || filters.kinds.includes(item)),
  );
}

const periods = [
  { value: "0", label: "All time" },
  { value: "30", label: "Last 30 days" },
  { value: "90", label: "Last 90 days" },
  { value: "365", label: "Last year" },
];
const chats = $derived(catalogue.data?.all ?? []);
const agentOptions = $derived([
  { value: "", label: "Every agent" },
  ...[...new Set(chats.map((chat) => chat.agent))]
    .sort()
    .map((agent) => ({ value: agent, label: agentInfo(agent).name })),
]);
const projectOptions = $derived([
  { value: "", label: "Every project" },
  ...[...new Set(chats.map((chat) => chat.project).filter(Boolean))]
    .sort()
    .map((project) => ({ value: project, label: project.split(/[\\/]/).at(-1) ?? project })),
]);
</script>

<div class="ge">
  <header class="ge-h">
    <h1 class="h1">Graph</h1>
    <p class="meta">The links Mash keeps between your projects, chats, topics, choices, files and memories. Start from one, then expand.</p>
  </header>

  <div class="ge-find" role="search">
    <label class="ge-field">
      <Icon icon={MagnifyingGlassIcon} size={16} />
      <span class="sr-only">Find a starting point</span>
      <input type="search" placeholder="Find a project, chat, topic, subject, file or memory" autocomplete="off" spellcheck="false" value={text} oninput={(event) => typing(event.currentTarget.value)} />
    </label>
    {#if typed.length >= 2 && text}
      <ul class="ge-found" aria-label="Starting points">
        {#each found.data ?? [] as item (item.id)}
          <li>
            <button type="button" onclick={() => start(item)}>
              <span style:color={`var(${kindRole[item.ref.kind]})`}><Icon icon={graphIcons[item.ref.kind]} size={15} /></span>
              <span class="ge-ft">{nodeTitle(item, 80)}</span>
              <span class="ge-fl">{nodeLine(item)}</span>
            </button>
          </li>
        {:else}
          <li class="meta ge-fn">{found.isFetching ? "Looking…" : found.isError ? found.error?.message : "Nothing matches."}</li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="ge-filters">
    <FilterMenu label={periods.find((item) => item.value === String(filters.days))?.label ?? "All time"} active={filters.days > 0} options={periods} selected={[String(filters.days)]} choose={(value) => choose("days", Number(value))}>
      {#snippet icon()}<Icon icon={CalendarBlankIcon} size={15} />{/snippet}
    </FilterMenu>
    <FilterMenu label={filters.kinds.length === nodeKinds.length ? "Every kind" : `${filters.kinds.length} kinds`} active={filters.kinds.length < nodeKinds.length - 1} multiple options={nodeKinds.map((kind) => ({ value: kind, label: kindNames[kind].many }))} selected={filters.kinds} choose={toggleKind}>
      {#snippet icon()}<Icon icon={FunnelIcon} size={15} />{/snippet}
      {#snippet optionIcon(kind)}<Icon icon={graphIcons[kind as NodeKind]} size={15} />{/snippet}
    </FilterMenu>
    <FilterMenu label={agentOptions.find((item) => item.value === filters.agent)?.label ?? "Every agent"} active={!!filters.agent} options={agentOptions} selected={[filters.agent]} choose={(value) => choose("agent", value)}>
      {#snippet icon()}<Icon icon={RobotIcon} size={15} />{/snippet}
    </FilterMenu>
    <FilterMenu label={projectOptions.find((item) => item.value === filters.project)?.label ?? "Every project"} active={!!filters.project} options={projectOptions} selected={[filters.project]} choose={(value) => choose("project", value)}>
      {#snippet icon()}<Icon icon={FolderIcon} size={15} />{/snippet}
    </FilterMenu>
  </div>

  {#if !root}
    <EmptyState card title="Start from something">
      Find a project, a chat, a topic, a subject you made choices about, a file or a memory above, or choose “Explore links” on its page.
    </EmptyState>
  {:else}
    {#if failure}<p class="ge-fail" role="alert">{failure}</p>{/if}
    {#if note}<p class="meta ge-note">{note}</p>{/if}
    <div class="ge-body">
      <div class="ge-draw">
        <GraphCanvas {shown} {selected} onselect={(id) => (selected = id)} label={`Links around ${node ? nodeTitle(node) : "the starting point"}`} />
      </div>
      <aside class="ge-side">
        {#if node}
          <GraphPanel
            {shown}
            {node}
            {busy}
            onselect={(id) => (selected = id)}
            onexpand={(limit) => expand(node.ref, limit, false)}
            onremove={() => {
              shown = remove(shown, node.id);
              selected = shown.nodes.has(nodeId(root)) ? nodeId(root) : null;
            }}
          />
        {:else if busy}
          <p class="meta">Reading links…</p>
        {:else}
          <p class="meta">Select a node to see its links.</p>
        {/if}
      </aside>
    </div>
  {/if}
</div>

<style>
  .ge {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }
  .ge-h .meta {
    margin: 4px 0 0;
  }
  .ge-find {
    position: relative;
  }
  .ge-field {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    padding: 0 12px;
    border-radius: var(--radius-field);
    background: var(--surface-field);
    box-shadow: 0 0 0 var(--stroke-outline) var(--line-outline);
    color: var(--text-muted);
  }
  .ge-field:focus-within {
    box-shadow: 0 0 0 2px var(--focus);
  }
  .ge-field input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    color: var(--text-strong);
    font: inherit;
    font-size: 14px;
  }
  .ge-found {
    position: absolute;
    z-index: 20;
    top: calc(100% + 6px);
    right: 0;
    left: 0;
    display: flex;
    flex-direction: column;
    max-height: 360px;
    margin: 0;
    padding: 5px;
    overflow-y: auto;
    border-radius: var(--radius-7);
    background: var(--surface-raised);
    box-shadow:
      0 0 0 var(--stroke-outline) var(--line-outline),
      var(--shadow-float);
    list-style: none;
  }
  .ge-found button {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    gap: 2px 9px;
    width: 100%;
    padding: 7px 9px;
    border: 0;
    border-radius: var(--radius-5);
    background: none;
    color: var(--text-body);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .ge-found button:hover,
  .ge-found button:focus-visible {
    background: var(--surface-hover);
    outline: 0;
  }
  .ge-ft {
    overflow: hidden;
    font-size: 13.5px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ge-fl {
    grid-column: 2;
    color: var(--text-muted);
    font-size: 12px;
  }
  .ge-fn {
    padding: 8px 9px;
  }
  .ge-filters {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ge-fail {
    margin: 0;
    color: var(--status-bad-text);
    font-size: 13px;
  }
  .ge-note {
    margin: 0;
    font-size: 12.5px;
  }
  .ge-body {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 320px;
    gap: 16px;
    min-height: 520px;
  }
  .ge-draw {
    min-height: 520px;
  }
  .ge-side {
    min-width: 0;
    max-height: 640px;
    overflow-y: auto;
  }
  @media (max-width: 860px) {
    .ge-body {
      grid-template-columns: minmax(0, 1fr);
    }
    .ge-draw {
      height: 58vh;
      min-height: 300px;
    }
    .ge-side {
      max-height: none;
    }
  }
</style>
