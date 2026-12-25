<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import Icon from "$lib/components/Icon.svelte";
import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
import brandMark from "../assets/ragabond/ragabond-mark-red.svg";
import { agentInfo, isAgent } from "../lib/agents";
import {
  coverageNote,
  type Filters,
  find,
  focusOf,
  type GraphNode,
  graphHref,
  kindNames,
  type NodeKind,
  type NodeRef,
  neighbourhood,
  nodeId,
  nodeKinds,
  nodeTitle,
  noFilters,
} from "../lib/graph";
import { graphIcons } from "../lib/graphIcons";
import { settle } from "../lib/graphLayout";
import { merge, nothingShown, remove, type Shown } from "../lib/graphShown";
import { navigate } from "../lib/navigation";
import { stableRead } from "../lib/queries";
import { createScoped } from "../lib/scoped.svelte";
import AgentMark from "./AgentMark.svelte";
import GraphCanvas from "./GraphCanvas.svelte";
import GraphPanel from "./GraphPanel.svelte";
import MachineFilter from "./MachineFilter.svelte";

// The explorer reads stored links one hop at a time.
// It starts from a search, or from the node a page sent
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
const changedKinds = $derived(
  filters.kinds.length !== noFilters.kinds.length ||
    noFilters.kinds.some((kind) => !filters.kinds.includes(kind)),
);
const activeFilterCount = $derived(
  Number(filters.days !== noFilters.days) +
    Number(changedKinds) +
    Number(filters.agent !== noFilters.agent) +
    Number(filters.project !== noFilters.project),
);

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
    failure = error instanceof Error ? error.message : "Ragabond could not read the links.";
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
function toggleKind(kind: NodeKind): void {
  const on = filters.kinds.includes(kind);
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
  <div class="ge-context">
  <header class="ge-h">
    <h1 class="h1">Graph</h1>
    <p class="meta">Chats and what links them.</p>
  </header>

  <MachineFilter place="bar" />
  <div class="ge-find" role="search">
    <label class="ge-field">
      <span class="ge-search-icon" aria-hidden="true"></span>
      <span class="sr-only">Find a starting point</span>
      <input type="search" placeholder="Find a starting point" autocomplete="off" spellcheck="false" value={text} oninput={(event) => typing(event.currentTarget.value)} />
    </label>
    {#if typed.length >= 2 && text}
      <ul class="ge-found" aria-label="Starting points">
        {#each found.data ?? [] as item (item.id)}
          <li>
            <button type="button" onclick={() => start(item)}>
              {#if item.ref.kind === "chat" && item.detail && isAgent(item.detail)}
                <AgentMark agent={item.detail} size="sm" />
              {:else}
                <Icon icon={graphIcons[item.ref.kind]} size={15} />
              {/if}
              <span class="ge-ft">{nodeTitle(item, 80)}</span>
            </button>
          </li>
        {:else}
          <li class="meta ge-fn">{found.isFetching ? "Looking…" : found.isError ? found.error?.message : "Nothing matches."}</li>
        {/each}
      </ul>
    {/if}
  </div>

  <div class="ge-filters">
    <DropdownMenu.Root>
      <DropdownMenu.Trigger class="btn" aria-label="Filter">
        <span class="ge-filter-icon" aria-hidden="true"></span>Filter
        {#if activeFilterCount > 0}
          <span class="ge-filter-count" aria-hidden="true">{activeFilterCount}</span>
        {/if}
      </DropdownMenu.Trigger>
      <DropdownMenu.ContentStatic class="max-h-[50vh] min-w-max" aria-label="Graph filters">
        <DropdownMenu.RadioGroup value={String(filters.days)} aria-label="Time">
          {#each periods as option (option.value)}
            <DropdownMenu.RadioItem value={option.value} onSelect={() => choose("days", Number(option.value))}>
              {option.label}
            </DropdownMenu.RadioItem>
          {/each}
        </DropdownMenu.RadioGroup>
        <div role="group" aria-label="Kinds">
          {#each nodeKinds as kind (kind)}
            <DropdownMenu.CheckboxItem checked={filters.kinds.includes(kind)} closeOnSelect={false} onCheckedChange={() => toggleKind(kind)}>
              {kindNames[kind].many}
            </DropdownMenu.CheckboxItem>
          {/each}
        </div>
        <DropdownMenu.RadioGroup value={filters.agent} aria-label="Agent">
          {#each agentOptions as option (option.value)}
            <DropdownMenu.RadioItem value={option.value} onSelect={() => choose("agent", option.value)}>
              {option.label}
            </DropdownMenu.RadioItem>
          {/each}
        </DropdownMenu.RadioGroup>
        <DropdownMenu.RadioGroup value={filters.project} aria-label="Project">
          {#each projectOptions as option (option.value)}
            <DropdownMenu.RadioItem value={option.value} onSelect={() => choose("project", option.value)}>
              {option.label}
            </DropdownMenu.RadioItem>
          {/each}
        </DropdownMenu.RadioGroup>
      </DropdownMenu.ContentStatic>
    </DropdownMenu.Root>
  </div>

  {#if root}
      <aside class="ge-side">
        {#if failure}<p class="ge-fail" role="alert">{failure}</p>{/if}
        {#if note}<p class="meta ge-note">{note}</p>{/if}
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
  {/if}
  </div>

  {#if root}
    <div class="ge-draw">
      <GraphCanvas {shown} {selected} onselect={(id) => (selected = id)} label={`Links around ${node ? nodeTitle(node) : "the starting point"}`} />
    </div>
  {:else}
    <section class="ge-start">
      <img src={brandMark} alt="" width="64" />
      <h2>Start from something</h2>
      <p class="meta">Pick a chat, project, topic or choice in the find field.</p>
    </section>
  {/if}
</div>

<style>
  :global(#app #main:has(> * > .ge)) {
    max-width: none;
    padding: 0;
  }
  .ge {
    display: grid;
    grid-template-columns: var(--band-context) minmax(0, 1fr);
    min-width: 0;
    min-height: 520px;
    background: var(--bg-field);
  }
  .ge-context {
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-width: 0;
    padding: 16px;
    border-inline-end: 1px solid var(--graph-divider);
  }
  .ge-h h1 {
    font: var(--type-title);
  }
  .ge-h .meta {
    margin: 4px 0 0;
    font: var(--type-list-sm);
  }
  .ge-find {
    position: relative;
  }
  .ge-field {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding: 0 12px;
    border-radius: var(--radius-5);
    background: var(--bg-selected);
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
    font: var(--type-list);
  }
  .ge-field input::placeholder {
    color: var(--text-faint);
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
    gap: 8px;
    width: 100%;
    height: 36px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-5);
    background: none;
    color: var(--text-body);
    font: var(--type-list);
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
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ge-fn {
    padding: 8px 9px;
  }
  .ge-filters {
    position: relative;
    align-self: flex-start;
  }
  .ge-filter-icon,
  .ge-search-icon {
    flex: none;
    width: 20px;
    height: 20px;
    background: currentColor;
    mask: url("../assets/ragabond/icons/funnel.svg") center / contain no-repeat;
  }
  .ge-search-icon {
    width: 16px;
    height: 16px;
    mask-image: url("../assets/ragabond/icons/magnifying-glass.svg");
  }
  .ge-filter-count {
    display: inline-grid;
    width: 18px;
    height: 18px;
    place-items: center;
    border-radius: var(--radius-round);
    background: var(--brand-red);
    color: var(--on-red);
    font: var(--type-group);
  }
  .ge-start {
    display: grid;
    align-content: center;
    justify-items: center;
    gap: 8px;
    padding: 48px 16px;
  }
  .ge-start h2 {
    margin: 0;
    font: var(--type-section);
  }
  .ge-start .meta {
    margin: 0;
    font: var(--type-list);
  }
  .ge-fail {
    margin: 0;
    color: var(--text-body);
    font: var(--type-list-sm);
  }
  .ge-note {
    margin: 0 0 12px;
    font: var(--type-list-sm);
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
    .ge {
      display: flex;
      flex-direction: column;
      gap: 12px;
    }
    .ge-context {
      display: contents;
    }
    .ge-draw {
      height: 58vh;
      min-height: 300px;
    }
    .ge-side {
      order: 1;
      max-height: none;
    }
  }
</style>
