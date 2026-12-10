<script lang="ts">
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { type AreaTag, areaProjects, areaRows } from "../lib/reflection";
import { percent } from "../lib/reflectionFacts";

// "What you prioritize": the areas the month's chats attended to, as Mash
// counted them from the writer's tags, a chat in at most two. Each bar is
// the share of chats; a project's breakdown shares its own chats.
let { areas, project = null }: { areas: readonly AreaTag[]; project?: string | null } = $props();
let chosen = $state("all");
$effect(() => {
  chosen = project ?? "all";
});
const projects = $derived(areaProjects(areas));
const rows = $derived(areaRows(areas, chosen === "all" ? null : chosen));
</script>

<section class="card priorities" aria-labelledby="reflection-priorities">
  <h2 class="eyebrow" id="reflection-priorities">What you prioritize</h2>
  {#if projects.length}
    <ToggleGroup.Root type="single" aria-label="Areas of" bind:value={() => chosen, (value) => { if (value) chosen = value; }}>
      <ToggleGroup.Item value="all">All</ToggleGroup.Item>
      {#each projects as name (name)}<ToggleGroup.Item value={name}>{name}</ToggleGroup.Item>{/each}
    </ToggleGroup.Root>
  {/if}
  {#if rows.length === 0}<p class="note">No chat {chosen === "all" ? "this month" : `in ${chosen}`} was tagged with an area.</p>{/if}
  {#each rows as row (row.area)}
    <div class="row">
      <div class="top"><b>{row.name}</b><span class="num">{percent(row.share)}</span></div>
      <div class="share-bar" role="img" aria-label="{row.name}: {percent(row.share)} of chats"><i style:width="{Math.max(row.share * 100, 1)}%"></i></div>
      <p>{row.covers} · {row.chats} {row.chats === 1 ? "chat" : "chats"}</p>
    </div>
  {/each}
  <p class="note">Share of {chosen === "all" ? "the month's" : `${chosen}'s`} chats; a chat can count toward two areas.</p>
</section>

<style>
  .priorities { display: grid; gap: 12px; }
  h2 { margin: 0; }
  .row { display: grid; gap: 5px; }
  .top { display: flex; align-items: center; gap: 8px; }
  .top b { color: var(--text-strong); font-weight: var(--weight-strong); }
  .top .num { margin-left: auto; color: var(--text-muted); font-variant-numeric: tabular-nums; }
  p { margin: 0; color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .note { color: var(--text-faint); }
  .share-bar { height: 6px; border-radius: var(--radius-pill); background: var(--surface-muted); overflow: hidden; }
  .share-bar i { display: block; height: 100%; border-radius: inherit; background: var(--accent); }
</style>
