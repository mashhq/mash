<script lang="ts">
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { type AreaTag, areaProjects, areaRows, type ReflectionContext } from "../lib/reflection";
import { areaChats, type ChatsSheet } from "../lib/reflectionChats";
import { percent } from "../lib/reflectionFacts";
import { areaIcons, areaTint } from "../lib/reflectionTints";
import { tintColor } from "../lib/topicIcons";
import ReflectionChats from "./ReflectionChats.svelte";
import TopicTile from "./TopicTile.svelte";

// "What you prioritize": the areas the month's chats attended to, as Mash
// counted them from the writer's tags, a chat in at most two. Each bar is
// the share of chats; a project's breakdown shares its own chats. An area
// keeps one icon and one colour, on its tile and its bar. With the
// month's context, a bar opens its chats in a sheet.
let {
  areas,
  project = null,
  context = null,
  periodName = "month",
}: {
  areas: readonly AreaTag[];
  project?: string | null;
  /** The month's chats, which a bar opens; without it the bars only show. */
  context?: ReflectionContext | null;
  periodName?: "month" | "period";
} = $props();
let sheet = $state<ChatsSheet | null>(null);
let sheetOpen = $state(false);
let chosen = $state("all");
$effect(() => {
  chosen = project ?? "all";
});
const projects = $derived(areaProjects(areas));
const rows = $derived(areaRows(areas, chosen === "all" ? null : chosen));
const scope = $derived(chosen === "all" ? null : chosen);
function chatsOf(area: AreaTag["area"]) {
  const tag = areas.find((item) => item.area === area);
  return context && tag ? areaChats(context, tag, scope) : [];
}
</script>

<section class="card priorities" aria-labelledby="reflection-priorities">
  <h2 class="eyebrow" id="reflection-priorities">What you prioritize</h2>
  {#if projects.length}
    <ToggleGroup.Root type="single" aria-label="Areas of" bind:value={() => chosen, (value) => { if (value) chosen = value; }}>
      <ToggleGroup.Item value="all">All</ToggleGroup.Item>
      {#each projects as name (name)}<ToggleGroup.Item value={name}>{name}</ToggleGroup.Item>{/each}
    </ToggleGroup.Root>
  {/if}
  {#if rows.length === 0}<p class="note">No chat {chosen === "all" ? `this ${periodName}` : `in ${chosen}`} was tagged with an area.</p>{/if}
  {#each rows as row (row.area)}
    {@const chats = chatsOf(row.area)}
    {#snippet head()}
      <span class="top"><b>{row.name}</b><span class="num">{percent(row.share)}</span></span>
      <span class="share-bar" role="img" aria-label="{row.name}: {percent(row.share)} of chats"><i style:width="{Math.max(row.share * 100, 1)}%" style:background={tintColor(areaTint(row.area))}></i></span>
    {/snippet}
    <div class="area">
    <TopicTile icon={areaIcons[row.area]} fallback="dots-three-circle" tint={areaTint(row.area)} />
    <div class="row">
      {#if chats.length}<button class="pick" type="button" aria-label="{row.name}, {percent(row.share)} of chats: open its {chats.length} {chats.length === 1 ? 'chat' : 'chats'}" onclick={() => { sheet = { title: row.name, lede: `${scope === null ? `This ${periodName}'s` : `${scope}'s`} chats about ${row.covers.toLowerCase()}, the busiest first.`, chats }; sheetOpen = true; }}>{@render head()}</button>
      {:else}{@render head()}{/if}
      <p>{row.covers} · {row.chats} {row.chats === 1 ? "chat" : "chats"}</p>
    </div>
    </div>
  {/each}
  <p class="note">Share of {chosen === "all" ? `the ${periodName}'s` : `${chosen}'s`} chats; a chat can count toward two areas.</p>
</section>
<ReflectionChats {sheet} bind:open={sheetOpen} />

<style>
  .priorities { display: grid; gap: 12px; }
  h2 { margin: 0; }
  .area { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: start; gap: 12px; }
  .row, .pick { display: grid; gap: 5px; min-width: 0; }
  .pick { width: 100%; margin: -4px -6px; padding: 4px 6px; border: 0; border-radius: var(--radius-4); background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; box-sizing: content-box; }
  .pick:hover { background: var(--surface-hover); }
  .top { display: flex; align-items: center; gap: 8px; }
  .top b { color: var(--text-strong); font-weight: var(--weight-strong); }
  .top .num { margin-left: auto; color: var(--text-muted); font-variant-numeric: tabular-nums; }
  p { margin: 0; color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .note { color: var(--text-faint); }
  .share-bar { display: block; height: 6px; border-radius: var(--radius-pill); background: var(--surface-muted); overflow: hidden; }
  .share-bar i { display: block; height: 100%; border-radius: inherit; background: var(--accent); }
</style>
