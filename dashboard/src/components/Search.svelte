<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import ChatsIcon from "phosphor-svelte/lib/ChatsIcon";
import TerminalIcon from "phosphor-svelte/lib/TerminalIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agentInfo } from "../lib/agents";
import { browse, isAgent, search } from "../lib/api";
import { asset } from "../lib/asset";
import { groupChats } from "../lib/browse";
import { chatKey, rankedMemory, savedFrom } from "../lib/memorySearch";
import { navigate } from "../lib/navigation";
import { onThisMachine } from "../lib/openIn";
import { searchQueryKey, stableRead } from "../lib/queries";
import { chatHref, recordsHref, router } from "../lib/route.svelte";
import { scopeText } from "../lib/scope.svelte";
import { createScoped } from "../lib/scoped.svelte";
import {
  type Applied,
  appliedHref,
  chatsParams,
  filtersOf,
  parseApplied,
  shows,
} from "../lib/search";
import { withoutCopies } from "../lib/sshCopies";
import MachineFilter from "./MachineFilter.svelte";
import MemoryResults from "./MemoryResults.svelte";
import OverviewResume from "./OverviewResume.svelte";
import QueryError from "./QueryError.svelte";
import SearchFilters from "./SearchFilters.svelte";
import SearchPreview from "./SearchPreview.svelte";
import SearchRow from "./SearchRow.svelte";
import TopSearch from "./TopSearch.svelte";

// Chats and search are one page: without a query it lists chats, newest
// first. The address is the applied search; the chips below are a draft
// until "Apply filters" is chosen, so results never change under the reader.
let { params }: { params: string } = $props();
const pageSize = 10;
const applied = $derived(parseApplied(params));
// What was searched, whichever of its results are shown.
const searched = $derived(chatsParams(params));
const filtered = $derived(
  applied.agents.length > 0 ||
    applied.machines.length > 0 ||
    applied.projects.length > 0 ||
    applied.days !== null,
);
const clearFiltersHref = $derived(
  appliedHref({ ...applied, agents: [], machines: [], projects: [], days: null, offset: 0 }),
);
const browseChatsHref = $derived(
  appliedHref({ ...applied, query: "", rank: "relevance", offset: 0 }),
);
let draft = $state<Applied>(untrack(() => parseApplied(params)));
// The list and the search follow the viewing scope chosen in the sidebar.
const catalogue = createScoped();
const scopeKey = $derived(catalogue.data ? scopeText(catalogue.data.scope) : "");
const chats = $derived(catalogue.data?.chats ?? []);

const options = $derived({
  agent: groupChats(chats, (chat) => chat.agent).map((group) => ({
    value: group.key,
    label: isAgent(group.key) ? agentInfo(group.key).name : group.key,
    count: group.chats.length,
  })),
  machine: groupChats(chats, (chat) => chat.machine).map((group) => ({
    value: group.key,
    label: group.key,
    count: group.chats.length,
  })),
  project: groupChats(
    chats.filter((chat) => chat.projectKey),
    (chat) => chat.projectKey,
  ).map((group) => ({
    value: group.key,
    label: group.name,
    count: group.chats.length,
  })),
});

const result = createQuery(() => ({
  ...stableRead,
  // A list of chats without a question follows the chat list as it updates;
  // a submitted search keeps its results until it is submitted again.
  queryKey: applied.query
    ? [...searchQueryKey(searched), scopeKey]
    : ["chat-list", searched, catalogue.dataUpdatedAt, scopeKey],
  placeholderData: (previous, query) => (query?.queryKey[1] === searched ? previous : undefined),
  enabled: catalogue.data !== undefined,
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const data = catalogue.data;
    if (!data) throw new Error("The chat list is not loaded yet.");
    if (applied.query) {
      const machines = data.scope.kind === "node" ? [data.scope.node] : applied.machines;
      const page = await search({ ...applied, machines }, data.localNode, signal);
      // A session copied over SSH is shown once, from the machine it ran on.
      // Mash itself leaves subagent chats out, unless asked, before it cuts
      // the page, so a page stays full.
      return {
        ...page,
        hits: withoutCopies(page.hits, data.all),
        total: null,
        first: applied.offset,
        folded: 0,
      };
    }
    const all = browse(data, filtersOf(applied), Date.now(), applied.subagents);
    const ordered = applied.sort === "old" ? [...all.hits].reverse() : all.hits;
    // A link to a page past the end, say after chats were forgotten, shows
    // the last page instead of claiming nothing matched.
    const lastPage = Math.max(0, Math.floor((ordered.length - 1) / pageSize) * pageSize);
    const first = Math.min(applied.offset, lastPage);
    return {
      ...all,
      hits: ordered.slice(first, first + pageSize),
      nextOffset: first + pageSize < ordered.length ? first + pageSize : null,
      total: ordered.length,
      first,
    };
  },
}));
const view = $derived(result.data);
const hits = $derived(view?.hits ?? []);
// Saved memory is searched beside the chats and shown as results of its own,
// above the first page of chats or alone. Its ranks are not comparable with
// a chat's, so the two are never mixed into one list.
const memory = createQuery(() => rankedMemory(applied.query, catalogue.data?.scope));
const onlyMemory = $derived(!!applied.query && applied.show === "memory");
const remembered = $derived(
  applied.show !== "chats" && (onlyMemory || view?.first === 0) ? (memory.data ?? []) : [],
);
const memoryHref = $derived(recordsHref(new URLSearchParams({ q: applied.query })));
const saved = createQuery(() => savedFrom(applied.query ? hits.map((hit) => hit.chat.id) : []));
function choose(next: string): void {
  const show = shows.find((option) => option.value === next)?.value;
  if (show) navigate(appliedHref({ ...applied, show }));
}
function page(offset: number): string {
  return appliedHref({ ...applied, offset });
}
const rangeLabel = $derived.by(() => {
  if (!view) return "";
  const first = view.first + 1;
  const last = view.first + hits.length;
  if (view.total !== null)
    return view.total > pageSize
      ? `${first.toLocaleString()}–${last.toLocaleString()} of ${view.total.toLocaleString()} chats`
      : `${view.total.toLocaleString()} chat${view.total === 1 ? "" : "s"}`;
  return `results ${first.toLocaleString()}–${last.toLocaleString()} for “${applied.query}”`;
});
// "19 chats · 11 subagent chats folded in": the list counts its own rows.
const hasSubagents = $derived((catalogue.data?.all ?? []).some((chat) => chat.subagent));
const withSubagentsHref = $derived(
  appliedHref({ ...applied, subagentHits: "included", offset: 0 }),
);
function searchAllMachines(): void {
  const href = appliedHref({ ...applied, machines: [], offset: 0 });
  navigate(`${href}&scope=all`);
}
const groups = $derived.by(() => {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const today = start.getTime();
  start.setDate(start.getDate() - 6);
  const week = start.getTime();
  const labels = ["Today", "This week", "Earlier"];
  const grouped = labels.map((label) => ({
    label,
    rows: [] as { hit: (typeof hits)[number]; index: number }[],
  }));
  hits.forEach((hit, index) => {
    const time = hit.chat.updatedMs ?? 0;
    grouped[time >= today ? 0 : time >= week ? 1 : 2]?.rows.push({ hit, index });
  });
  return grouped.filter(({ rows }) => rows.length > 0);
});
// The row the preview beside the list shows: the first, until the reader
// moves to another with the pointer or the keyboard.
let selected = $state(0);
$effect(() => {
  void params;
  selected = 0;
});
const current = $derived(hits[Math.min(selected, hits.length - 1)]);
// The preview needs width beside the list; a narrower screen opens the chat.
const wideQuery =
  typeof window === "undefined" ? undefined : window.matchMedia("(min-width: 1100px)");
let wide = $state(wideQuery?.matches ?? false);
$effect(() => {
  if (!wideQuery) return;
  const update = (): void => {
    wide = wideQuery.matches;
  };
  wideQuery.addEventListener("change", update);
  return () => wideQuery.removeEventListener("change", update);
});
const split = $derived(wide && !onlyMemory);
// The page is a full-width pair of panes only while it is the page shown:
// it stays mounted, hidden, while a chat is open.
const shown = $derived(router.current.page === "search");
/** Up and down move between rows, as they would in a list box. */
function step(event: KeyboardEvent): void {
  if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
  const rows = [
    ...(event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[data-row]"),
  ];
  const at = rows.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  const next = rows[at + (event.key === "ArrowDown" ? 1 : -1)];
  if (!next) return;
  event.preventDefault();
  next.focus();
}
</script>

<div class="sx" class:shown class:split>
<section class="sx-l" aria-label={applied.query ? "Results" : undefined}>
  <header class="sx-h">
    {#if shown}<TopSearch field="search-query" />{/if}
    {#if applied.query}<h1 class="sr-only">Search results</h1>{:else}<h1 class="h1">Chats</h1>{/if}
    <MachineFilter place="bar" />
    <SearchFilters {applied} bind:draft {options} {hasSubagents} resolvedIntent={view?.intent} />
    {#if applied.query}
      <ToggleGroup.Root type="single" aria-label="Show" value={applied.show} onValueChange={choose} class="self-start">
        {#each shows as show (show.value)}<ToggleGroup.Item value={show.value}>{show.label}</ToggleGroup.Item>{/each}
      </ToggleGroup.Root>
    {/if}
  </header>

  <div class="sx-b">
  <QueryError title="Couldn’t load chats" query={catalogue} />
  <QueryError title="Couldn’t load results" query={result} />
  {#if (result.isPending || catalogue.isPending) && !result.error && !catalogue.error}
    <div class="card" role="status">
      <p style:display="flex" style:align-items="center" style:gap="10px" style:font="600 13px var(--type-mono)"><Icon icon={TerminalIcon} size={16} />{applied.query ? "Searching…" : "Loading chats…"}</p>
      <div class="skel" style:width="62%"></div><div class="skel" style:width="86%"></div><div class="skel" style:width="54%"></div>
    </div>
  {/if}
  {#if view}
    {#each view.warnings as warning (warning)}<p class="meta" role="status">{warning}</p>{/each}
    {#if catalogue.data}<MemoryResults records={remembered} chats={catalogue.data.all} query={applied.query} {memoryHref} limit={onlyMemory ? 20 : 3} />{/if}
    {#if onlyMemory}
      {#if memory.data && !memory.data.length}
        <div class="card empty">
          <img src={asset("mashy.png")} alt="" />
          <h2>No saved memory matches</h2>
          <p>Nothing saved holds every word of “{applied.query}”. The chats may still mention it.</p>
          <div class="acts" style:justify-content="center"><a class="btn p" href={appliedHref({ ...applied, show: "all" })}><Icon icon={ChatsIcon} size={14} state="strong" />Show chats too</a></div>
        </div>
      {/if}
    {:else if !hits.length}
      {#if !split}
        {@render emptyResults(view.first)}
      {/if}
    {:else}
      <section id="reslist" aria-label="Chats">
        <div class="sx-rows" class:results={!!applied.query} role="presentation" onkeydown={step}>
          {#if applied.query}
            {#each hits as hit, index (JSON.stringify([hit.chat.machine, hit.chat.id, hit.messageId]))}
              {@render row(hit, index)}
            {/each}
          {:else}
            {#each groups as group (group.label)}
              <h2 class="group-label">{group.label}</h2>
              {#each group.rows as { hit, index } (JSON.stringify([hit.chat.machine, hit.chat.id]))}
                {@render row(hit, index)}
              {/each}
            {/each}
          {/if}
        </div>
        {#if view.first > 0 || view.nextOffset !== null}
          <nav class="hd mt-3.5 mx-2" aria-label="Pages">
            <span class="meta">{rangeLabel}</span>
            <span class="acts">
              {#if view.first > 0}<a class="btn sm" rel="prev" href={page(Math.max(0, view.first - pageSize))}><Icon icon={CaretLeftIcon} size={14} />Previous</a>{:else}<button class="btn sm" type="button" disabled><Icon icon={CaretLeftIcon} size={14} />Previous</button>{/if}
              {#if view.nextOffset !== null}<a class="btn sm" rel="next" href={page(view.nextOffset)}>Next<Icon icon={CaretRightIcon} size={14} /></a>{:else}<button class="btn sm" type="button" disabled>Next<Icon icon={CaretRightIcon} size={14} /></button>{/if}
            </span>
          </nav>
        {/if}
      </section>
    {/if}
  {/if}
  </div>
</section>
{#if split && shown}
  <div class="sx-p">
    {#if current}
      {#key JSON.stringify([current.chat.machine, current.chat.id, current.messageId])}
        {#if applied.query}
          <SearchPreview hit={current} query={applied.query} href={chatHref(current.chat.id, current.chat.machine, current.messageId)} />
        {:else}
          <OverviewResume chat={current.chat} local={onThisMachine(current.chat, catalogue.data?.localNode)} />
        {/if}
      {/key}
    {:else if view}
      {@render emptyResults(view.first)}
    {/if}
  </div>
{/if}
</div>

{#snippet row(hit: (typeof hits)[number], index: number)}
  <SearchRow
    compact
    chat={hit.chat}
    href={chatHref(hit.chat.id, hit.chat.machine, hit.messageId)}
    query={applied.query}
    saved={saved.data?.get(chatKey(hit.chat.machine, hit.chat.id)) ?? []}
    selected={split && index === selected}
    onselect={() => (selected = index)}
  />
{/snippet}

{#snippet emptyResults(first: number)}
  <section class="search-empty">
    <h2>{first > 0 ? "No results on this page" : applied.query ? "No chats match" : "No chats to show"}</h2>
    <div class="recovery">
      {#if first > 0}
        <a href={page(0)}>First page</a>
      {:else if applied.query}
        <a href={withSubagentsHref}>Include subagent chats</a>
        <button type="button" onclick={searchAllMachines}>Search all machines</button>
        <a href={browseChatsHref}>Clear search</a>
      {:else if filtered}
        <a href={clearFiltersHref}>Clear filters</a>
      {:else}
        <a href="https://ragabond.ai/troubleshooting/#nothing-is-indexed-yet" target="_blank" rel="noreferrer">Check history setup</a>
      {/if}
    </div>
  </section>
{/snippet}

<style>
  /* While it is the page shown, search takes the whole column beside the
     rail: the list on the left and, when there is room, the preview on the
     right, split by a hairline, as the wireframes draw them. */
  :global(#app #main:has(> * > .sx.shown)) {
    max-width: none;
    padding-block: 0;
    padding-inline: 0;
    gap: 0;
  }
  .sx {
    display: flex;
    align-items: stretch;
    min-height: 100%;
    flex: 1;
  }
  .sx-l {
    flex: 2 1 440px;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .split .sx-l {
    flex: 0 0 var(--band-context);
    border-right: var(--border-divider);
  }
  .sx-h {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 18px 20px 12px;
    border-bottom: var(--border-divider);
  }
  .sx-b {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 12px 56px;
  }
  .sx-b > :global(.card) {
    margin: 8px;
  }
  .sx-rows {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  :global(.sx-label) {
    padding: 4px 8px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
  }
  :global(.sx-label a) {
    color: inherit;
  }
  .group-label { color: var(--text-faint); font: var(--type-group); margin: var(--space-16) var(--space-8) var(--space-4); }
  .search-empty { padding: var(--space-32); }
  .search-empty h2 { font: var(--type-title); }
  .recovery { display: flex; flex-wrap: wrap; gap: var(--space-8); margin-top: var(--space-16); }
  .recovery :is(a, button) { font: var(--type-list); color: var(--text-body); padding: var(--space-8) var(--space-12); background: var(--bg-selected); border-radius: var(--radius-control); }
  .sx-p {
    flex: 1 1 340px;
    min-width: 0;
  }
  .sx-p > :global(.pv) {
    position: sticky;
    top: 0;
    min-height: 0;
    height: 100dvh;
    overflow-y: auto;
  }
  @media (max-width: 800px) {
    :global(#app #main:has(> * > .sx.shown)) {
      padding-right: 0;
    }
    .sx-h {
      padding: 14px 16px 12px;
    }
    .sx-b {
      padding: 8px 8px 96px;
    }
  }
</style>
