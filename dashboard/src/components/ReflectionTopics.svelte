<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agents } from "../lib/agents";
import { isAgent } from "../lib/api";
import type { ReflectionContext, Share, Topic } from "../lib/reflection";
import {
  type ChatsSheet,
  contextChats,
  repositoryChats,
  type SheetChat,
} from "../lib/reflectionChats";
import { type Facts, percent, topShares } from "../lib/reflectionFacts";
import { projectTints, sectionIcons } from "../lib/reflectionTints";
import { paletteTint, type TileTint, tintColor } from "../lib/topicIcons";
import ReflectionChats from "./ReflectionChats.svelte";
import TopicTile from "./TopicTile.svelte";

// What the month went to. Topics are named by the writer and counted by Mash
// as their share of the month's chats; before anything is written, the
// repositories stand in, the six largest and the rest as "Other". Each row
// leads with its topic icon on a tile in the row's own colour, which its
// share bar and its chats on the map share. The
// month's map follows the list. Agents and machines are a fold below, cut
// the same way. With the month's context, a row opens its chats in a sheet.
let {
  topics,
  facts,
  context = null,
  breakdown = false,
  periodName = "month",
  children,
}: {
  topics: readonly Topic[] | null;
  facts: Facts;
  /** The month's chats, which a row opens; without it the rows only show. */
  context?: ReflectionContext | null;
  breakdown?: boolean;
  periodName?: "month" | "period";
  /** The map of the month, under the list. */
  children?: Snippet;
} = $props();
let sheet = $state<ChatsSheet | null>(null);
let sheetOpen = $state(false);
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
        folded: repository.folded,
      })),
);
const tints = $derived(projectTints(context));
/** A topic's colour is its place in the list; a repository's is its project's. */
function tintOf(row: (typeof rows)[number], index: number): TileTint {
  if ("chats" in row) return paletteTint(index);
  if (row.folded) return "neutral";
  // Without the month's context a repository still keeps a colour of its own.
  const tint = tints(row.name);
  return tint === "neutral" ? paletteTint(index) : tint;
}
/** A row's chats, when the month's context has them. */
function chatsOf(row: (typeof rows)[number]): readonly SheetChat[] | null {
  if (!context) return null;
  if ("chats" in row) return contextChats(context, row.chats);
  return row.folded ? null : repositoryChats(context, row.name);
}
function pick(name: string, chats: readonly SheetChat[]): void {
  sheet = {
    title: name,
    lede: named
      ? `The chats Bondito put in this topic this ${periodName}, the busiest first.`
      : `This ${periodName}'s chats in ${name}, the busiest first.`,
    chats,
  };
  sheetOpen = true;
}
const agentName = (name: string): string => (isAgent(name) ? agentInfo(name).name : name);
</script>

{#snippet bar(share: number, label: string, tint?: TileTint)}<span class="share-bar" role="img" aria-label="{label}: {percent(share)}"><i style:width="{Math.max(share * 100, 1)}%" style:background={tint === undefined || tint === "neutral" ? undefined : tintColor(tint)}></i></span>{/snippet}
{#snippet mini(items: readonly Share[], name: (value: string) => string)}
  {#each topShares(items) as item, index (index)}{@const label = item.folded ? "Other" : name(item.name)}<div class="mini"><span>{label}</span>{@render bar(item.share, label)}<span class="num">{percent(item.share)}</span></div>{/each}
{/snippet}

<section class="card topics" aria-labelledby="reflection-worked">
  <h2 class="eyebrow" id="reflection-worked">What you worked on</h2>
  {#if rows.length === 0}<p class="empty-note">No chats in this period.</p>{/if}
  {#each rows as row, index (index)}
    {@const chats = chatsOf(row)}
    {@const tint = tintOf(row, index)}
    {#snippet head()}
      <span class="top"><b>{row.name}</b>{#if row.repository}<span class="mchip">{row.repository}</span>{/if}{#if row.share !== null}<span class="num">{percent(row.share)}</span>{/if}</span>
      {#if row.share !== null}{@render bar(row.share, row.name, tint)}{/if}
    {/snippet}
    <div class="topic-row">
    <TopicTile icon={"icon" in row ? row.icon : null} fallback={"chats" in row ? sectionIcons.topic : row.folded ? sectionIcons.topic : sectionIcons.repository} {tint} />
    <div class="topic">
      {#if chats?.length}<button class="pick" type="button" aria-label="{row.name}{row.share !== null ? `, ${percent(row.share)}` : ''}: open its {chats.length} {chats.length === 1 ? 'chat' : 'chats'}" onclick={() => pick(row.name, chats)}>{@render head()}</button>
      {:else}{@render head()}{/if}
      {#if row.description}<p>{row.description}</p>{/if}
    </div>
    </div>
  {/each}
  {#if !named && rows.length}<p class="note">By repository. Topics appear once the {periodName} is written.</p>{/if}
  {@render children?.()}
  {#if facts.agents.length || facts.machines.length}<button class="toggle" type="button" aria-expanded={open} onclick={() => (open = !open)}>By agent and machine<Icon icon={CaretRightIcon} size={14} /></button>{/if}
  {#if open && (facts.agents.length || facts.machines.length)}
    <div class="split">
      <div><h3>Agent</h3>{@render mini(facts.agents, agentName)}</div>
      <div><h3>Machine</h3>{@render mini(facts.machines, (name) => name)}</div>
    </div>
  {/if}
</section>
<ReflectionChats {sheet} bind:open={sheetOpen} />

<style>
  .topics { display: grid; gap: 14px; }
  h2 { margin: 0; }
  .topic-row { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: start; gap: 12px; }
  .topic, .pick { display: grid; gap: 6px; min-width: 0; }
  .pick { width: 100%; margin: -4px -6px; padding: 4px 6px; border: 0; border-radius: var(--radius-4); background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; box-sizing: content-box; }
  .pick:hover { background: var(--surface-hover); }
  .top { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .top b { min-width: 0; overflow-wrap: anywhere; color: var(--text-strong); font-weight: var(--weight-strong); }
  .top .num { margin-left: auto; color: var(--text-muted); font-variant-numeric: tabular-nums; }
  .mchip { font-size: 11.5px; }
  p { margin: 0; color: var(--text-muted); font-size: 13px; line-height: 1.5; }
  .note, .empty-note { font-size: 12.5px; color: var(--text-faint); }
  .share-bar { display: block; height: 6px; border-radius: var(--radius-pill); background: var(--surface-muted); overflow: hidden; }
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
