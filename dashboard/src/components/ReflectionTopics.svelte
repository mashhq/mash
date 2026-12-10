<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { agents } from "../lib/agents";
import { isAgent } from "../lib/api";
import type { Share, Topic } from "../lib/reflection";
import { type Facts, percent, topShares } from "../lib/reflectionFacts";

// What the month went to. Topics are named by the writer and counted by Mash
// as their share of the month's chats; before anything is written, the
// repositories stand in, the six largest and the rest as "Other". The
// month's map follows the list. Agents and machines are a fold below, cut
// the same way.
let {
  topics,
  facts,
  breakdown = false,
  children,
}: {
  topics: readonly Topic[] | null;
  facts: Facts;
  breakdown?: boolean;
  /** The map of the month, under the list. */
  children?: Snippet;
} = $props();
let open = $state(false);
$effect(() => {
  open = breakdown;
});
const named = $derived(topics !== null && topics.length > 0);
const rows = $derived(
  named && topics
    ? topics
    : topShares(facts.repositories).map((repository) => ({
        name: repository.name,
        share: repository.share,
        description: repository.folded
          ? `${repository.folded} more ${repository.folded === 1 ? "repository" : "repositories"}`
          : "",
        repository: null,
      })),
);
const agentName = (name: string): string => (isAgent(name) ? agents[name].name : name);
</script>

{#snippet bar(share: number, label: string)}<div class="share-bar" role="img" aria-label="{label}: {percent(share)}"><i style:width="{Math.max(share * 100, 1)}%"></i></div>{/snippet}
{#snippet mini(items: readonly Share[], name: (value: string) => string)}
  {#each topShares(items) as item, index (index)}{@const label = item.folded ? "Other" : name(item.name)}<div class="mini"><span>{label}</span>{@render bar(item.share, label)}<span class="num">{percent(item.share)}</span></div>{/each}
{/snippet}

<section class="card topics" aria-labelledby="reflection-worked">
  <h2 class="eyebrow" id="reflection-worked">What you worked on</h2>
  {#if rows.length === 0}<p class="empty-note">No chats in this period.</p>{/if}
  {#each rows as row, index (index)}
    <div class="topic">
      <div class="top"><b>{row.name}</b>{#if row.repository}<span class="mchip">{row.repository}</span>{/if}{#if row.share !== null}<span class="num">{percent(row.share)}</span>{/if}</div>
      {#if row.share !== null}{@render bar(row.share, row.name)}{/if}
      {#if row.description}<p>{row.description}</p>{/if}
    </div>
  {/each}
  {#if !named && rows.length}<p class="note">By repository. Topics appear once the month is written.</p>{/if}
  {@render children?.()}
  {#if facts.agents.length || facts.machines.length}<button class="toggle" type="button" aria-expanded={open} onclick={() => (open = !open)}>By agent and machine<Icon icon={CaretRightIcon} size={14} /></button>{/if}
  {#if open && (facts.agents.length || facts.machines.length)}
    <div class="split">
      <div><h3>Agent</h3>{@render mini(facts.agents, agentName)}</div>
      <div><h3>Machine</h3>{@render mini(facts.machines, (name) => name)}</div>
    </div>
  {/if}
</section>

<style>
  .topics { display: grid; gap: 14px; }
  h2 { margin: 0; }
  .topic { display: grid; gap: 6px; }
  .top { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .top b { min-width: 0; overflow-wrap: anywhere; color: var(--text-strong); font-weight: var(--weight-strong); }
  .top .num { margin-left: auto; color: var(--text-muted); font-variant-numeric: tabular-nums; }
  .mchip { font-size: 11.5px; }
  p { margin: 0; color: var(--text-muted); font-size: 13px; line-height: 1.5; }
  .note, .empty-note { font-size: 12.5px; color: var(--text-faint); }
  .share-bar { height: 6px; border-radius: var(--radius-pill); background: var(--surface-muted); overflow: hidden; }
  .share-bar i { display: block; height: 100%; border-radius: inherit; background: var(--accent); }
  .toggle { justify-self: start; display: inline-flex; align-items: center; gap: 6px; padding: 4px 0; border: 0; background: none; color: var(--text-body); font-weight: var(--weight-label); cursor: pointer; }
  .toggle:hover { color: var(--text-strong); }
  .toggle[aria-expanded="true"] :global(svg) { transform: rotate(90deg); }
  .split { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 14px 24px; }
  h3 { margin: 0 0 6px; font-size: 12px; color: var(--text-muted); font-weight: var(--weight-label); }
  .mini { display: grid; grid-template-columns: minmax(84px, 9em) minmax(0, 1fr) 3.2em; align-items: center; gap: 10px; padding: 3px 0; font-size: 13px; }
  .mini span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .mini .num { text-align: right; color: var(--text-muted); font-variant-numeric: tabular-nums; }
</style>
