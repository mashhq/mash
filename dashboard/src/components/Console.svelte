<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import LockIcon from "phosphor-svelte/lib/LockIcon";
import MagnifyingGlassIcon from "phosphor-svelte/lib/MagnifyingGlassIcon";
import Icon from "$lib/components/Icon.svelte";
import { read } from "../lib/api";
import { groupOrder, locked, parseConsole } from "../lib/console";
import { stableRead } from "../lib/queries";
import { serviceAccessOptions, serviceOptions } from "../lib/services.svelte";
import AgentSetupList from "./AgentSetupList.svelte";
import MoreDetails from "./MoreDetails.svelte";
import QueryError from "./QueryError.svelte";
import Skeleton from "./Skeleton.svelte";
import ToolDetail from "./ToolDetail.svelte";

// The tools an agent can call on Mash, listed from the server's own
// description of them: a list grouped by what each tool touches, and the
// chosen tool beside it. On a narrow screen there is no room beside the
// list, so the chosen tool opens under its own row instead.
const listing = createQuery(() => ({
  ...stableRead,
  queryKey: ["console-tools"],
  queryFn: async ({ signal }) =>
    parseConsole(await read("/api/console/tools", new URLSearchParams(), signal)),
}));
let filter = $state("");
// On a wide screen the page opens on `search`, the tool agents call most, so
// the pane beside the list shows what a tool looks like; once the reader
// picks or closes a tool, their choice stands. A narrow screen opens none.
let open = $state("");
let touched = $state(false);
function choose(name: string): void {
  touched = true;
  open = name;
}
let values = $state<Record<string, string>>({});
let wide = $state(false);
$effect(() => {
  const query = matchMedia("(min-width: 900px)");
  const update = () => {
    wide = query.matches;
  };
  update();
  query.addEventListener("change", update);
  return () => query.removeEventListener("change", update);
});

const tools = $derived(listing.data?.tools ?? []);
const matching = $derived.by(() => {
  const words = filter.trim().toLowerCase();
  return words
    ? tools.filter((tool) => `${tool.name} ${tool.about}`.toLowerCase().includes(words))
    : tools;
});
const sections = $derived(
  groupOrder
    .map((name) => ({ name, tools: matching.filter((tool) => tool.group === name) }))
    .filter((section) => section.tools.length),
);
$effect(() => {
  if (!touched && wide && !open && tools.some((tool) => tool.name === "search")) open = "search";
});
// Which agents reach Mash on this machine: the same agent setup the Agents
// page shows, when this dashboard can check it.
const access = createQuery(() => serviceAccessOptions);
const fleet = createQuery(() => serviceOptions(access.data !== undefined));
const own = $derived(access.data?.localNode ?? "");
const reachable = $derived(
  fleet.data?.some((machine) => machine.id === own && machine.reachable) ?? false,
);
const runnable = $derived(tools.filter((tool) => tool.readOnly).length);
// A chosen tool the filter hides is put away with its row.
const chosen = $derived(matching.find((entry) => entry.name === open));
</script>

{#snippet detail()}
  {#if chosen}
    {#key chosen.name}<ToolDetail entry={chosen} bind:values />{/key}
  {/if}
{/snippet}

<div class="hd" style:align-items="flex-end">
  <div style:min-width="0">
    <h1 class="h1">Tools</h1>
    <p class="meta" style:max-width="64ch" style:margin-top="4px">Which agents can reach Ragabond, and every tool they can call, with what it takes and what it returns. Run the read-only ones here and see exactly what comes back.</p>
  </div>
</div>
{#snippet reference()}
  {#if listing.data}<p class="meta">These tools are from build <span class="mono">{listing.data.build.slice(0, 8)}</span>, contract <span class="mono">{listing.data.contract.slice(0, 8)}</span>.</p>{/if}
{/snippet}
<QueryError title="Couldn’t load the tool list" query={listing} />
{#if listing.isPending}<Skeleton rows={5} />{/if}
{#if !own || !reachable}
  {#if listing.data}<MoreDetails>{@render reference()}</MoreDetails>{/if}
{:else}
  <AgentSetupList machineId={own} enabled title="Connected agents" note="Connection lets an agent call these tools; the plugin and skill teach it when to." details={reference} />
{/if}
{#if listing.data}
  <section class="sec">
    <h2 class="h2">Tool explorer</h2>
    <div class="tx-count">
      <span class="meta" role="status">{tools.length} tools · {runnable} can run here · {tools.length - runnable} change data and are locked</span>
    </div>
    <div class="tx" class:picked={!!chosen}>
      <div class="card tx-list">
        <label class="tx-find"><Icon icon={MagnifyingGlassIcon} size={15} /><input type="search" aria-label="Filter tools" placeholder="Filter tools" autocomplete="off" bind:value={filter} /></label>
        {#if !sections.length}<p class="meta tx-none">No tool matches “{filter}”.</p>{/if}
        {#each sections as section (section.name)}
          <section class="ops" aria-label={section.name}>
            <h2 class="tx-g">{#if section.name === locked}<Icon icon={LockIcon} size={12} />Changes data · locked{:else}{section.name}{/if}</h2>
            <ul class="opl">
              {#each section.tools as entry (entry.name)}
                {@const expanded = open === entry.name}
                <li>
                  <button class="op-h" type="button" aria-expanded={expanded} onclick={() => choose(expanded ? "" : entry.name)}>
                    <code class="op-n">{entry.name}</code>
                    <span class="op-k" class:ok={entry.readOnly}>{entry.readOnly ? "READ" : "WRITE"}</span>
                  </button>
                  {#if expanded && !wide}<div class="tx-inline">{@render detail()}</div>{/if}
                </li>
              {/each}
            </ul>
          </section>
        {/each}
      </div>
      {#if wide}
        <div class="card tx-detail">
          {#if chosen}{@render detail()}{:else}<p class="meta">Choose a tool to see what it takes and what it returns. Tools that only read can be run here.</p>{/if}
        </div>
      {/if}
    </div>
  </section>
{/if}
