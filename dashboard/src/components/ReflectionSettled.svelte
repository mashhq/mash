<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import type { CitedRecord, MemoryFacts, ReflectionContext } from "../lib/reflection";
import { projectTints } from "../lib/reflectionTints";
import { chatHref, recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint, tintColor } from "../lib/topicIcons";
import TopicTile from "./TopicTile.svelte";

// "What you settled": the memory the month saved, by project, what it
// replaced and what it withdrew. Mash counts every number from the saved
// records; each row opens the record it shows, with the words it cites and
// the way to that message and to the record itself. A project's bar is in
// its colour, the same as on the rest of the page; a record's tile shows its
// topic, tinted by its kind.
let {
  memory,
  context = null,
  timeZone,
  opened = [],
  periodName = "month",
}: {
  memory: MemoryFacts;
  periodName?: "month" | "period";
  /** The month's context, which gives each project its colour on the page. */
  context?: ReflectionContext | null;
  /** The zone the month is counted in, for the days shown. */
  timeZone: string;
  /** Which rows are open at first, as "project/NAME", "change/N" or "ended/N"; for stories. */
  opened?: readonly string[];
} = $props();
let open = $state<readonly string[]>([]);
$effect(() => {
  open = opened;
});
function toggle(key: string): void {
  open = open.includes(key) ? open.filter((item) => item !== key) : [...open, key];
}
const tints = $derived(projectTints(context ?? null));
const barColor = (name: string | null | undefined) => {
  const tint = tints(name);
  return tint === "neutral" ? undefined : tintColor(tint);
};
const most = $derived(Math.max(1, ...memory.settled.map((project) => project.records)));
const plural = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;
const day = (at: string) =>
  new Date(at).toLocaleDateString(undefined, { month: "short", day: "numeric", timeZone });
const more = (shown: number, all: number) =>
  all > shown ? ` · ${all - shown} more not shown` : "";
</script>

{#snippet tile(record: CitedRecord, dim: boolean)}<TopicTile icon={record.icon} fallback={kindFallback[record.kind] ?? "pencil-simple"} tint={kindTint(record.kind)} {dim} compact />{/snippet}
{#snippet cited(record: CitedRecord)}
  <div class="cite">
    {#if record.evidence}
      <blockquote>“{record.evidence.quote}”</blockquote>
    {:else}
      <p class="gone">The message this rested on has changed or is gone.</p>
    {/if}
    <div class="where">
      <span>{record.kind} · saved {day(record.saved_at)}</span>
      {#if record.evidence}<a href={chatHref(record.evidence.chat_id, record.node, record.evidence.message_id)}>Open the message<Icon icon={CaretRightIcon} size={13} /></a>{/if}
      <a href={recordHref(record.record_id, record.node, "#/insights")}>Open the memory<Icon icon={CaretRightIcon} size={13} /></a>
    </div>
  </div>
{/snippet}

<section class="card settled" aria-labelledby="reflection-settled">
  <h2 class="eyebrow" id="reflection-settled">What you settled</h2>
  <p class="lede">
    {#if memory.saved}<b>{memory.saved} {memory.saved === 1 ? "memory" : "memories"}</b> saved this {periodName}{#if memory.standing < memory.saved}, {memory.standing} still standing{/if}.{:else}Nothing new was saved this {periodName}.{/if}
  </p>
  {#each memory.settled as project (project.name ?? "")}
    {@const key = `project/${project.name ?? ""}`}
    {@const on = open.includes(key)}
    <div class="row">
      <button type="button" class="pick" aria-expanded={on} aria-label="{project.name ?? 'No project'}: {plural(project.records, 'record')} saved. Show one" onclick={() => toggle(key)}>
        <span class="top"><b>{project.name ?? "No project"}</b><span class="num">{project.records}</span></span>
        <span class="share-bar"><i style:width="{(project.records / most) * 100}%" style:background={barColor(project.name)}></i></span>
      </button>
      {#if on}
        <p class="statement">{@render tile(project.example, false)}<span>{project.example.statement}{project.example.truncated ? "…" : ""}</span></p>
        {@render cited(project.example)}
      {/if}
    </div>
  {/each}
  {#if memory.changed_mind.length}
    <h3>Changed your mind</h3>
    {#each memory.changed_mind as change, index (index)}
      {@const key = `change/${index}`}
      {@const on = open.includes(key)}
      <div class="change">
        {@render tile(change.now, false)}
        <dl>
          <dt>Was</dt><dd><s>{change.was.statement}{change.was.truncated ? "…" : ""}</s></dd>
          <dt>Now</dt><dd>{change.now.statement}{change.now.truncated ? "…" : ""}</dd>
        </dl>
        <button type="button" class="more" aria-expanded={on} onclick={() => toggle(key)}>See both quotes<Icon icon={CaretRightIcon} size={13} /></button>
        <span class="meta">{change.now.project ?? "No project"} · {day(change.changed_at)}</span>
        {#if on}{@render cited(change.was)}{@render cited(change.now)}{/if}
      </div>
    {/each}
  {/if}
  {#if memory.ended.length}
    <h3>Withdrawn</h3>
    {#each memory.ended as ended, index (index)}
      {@const key = `ended/${index}`}
      {@const on = open.includes(key)}
      <div class="change">
        {@render tile(ended.record, true)}
        <dl><dt>Ended</dt><dd><s>{ended.record.statement}{ended.record.truncated ? "…" : ""}</s></dd></dl>
        <button type="button" class="more" aria-expanded={on} onclick={() => toggle(key)}>See the record<Icon icon={CaretRightIcon} size={13} /></button>
        <span class="meta">{ended.record.project ?? "No project"} · withdrawn {day(ended.ended_at)}</span>
        {#if on}{@render cited(ended.record)}{/if}
      </div>
    {/each}
  {/if}
  <p class="note">Counted by Ragabond from your saved memory{more(memory.changed_mind.length, memory.changes)}{more(memory.ended.length, memory.endings)}.</p>
</section>

<style>
  .settled { display: grid; gap: 12px; }
  h2, h3, p, dl, dd { margin: 0; }
  h3 { margin-top: 4px; color: var(--text-strong); font-size: 14px; font-weight: var(--weight-strong); }
  .lede { color: var(--text-body); font-size: 15px; line-height: 1.5; }
  .lede b { color: var(--text-strong); font-weight: var(--weight-strong); }
  .row { display: grid; gap: 8px; }
  .pick { display: grid; gap: 5px; width: 100%; margin: -4px -6px; padding: 4px 6px; border: 0; border-radius: var(--radius-4); background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; box-sizing: content-box; }
  .pick:hover { background: var(--surface-hover); }
  .top { display: flex; align-items: center; gap: 8px; }
  .top b { color: var(--text-strong); font-weight: var(--weight-strong); }
  .num { margin-left: auto; color: var(--text-muted); font-variant-numeric: tabular-nums; }
  .share-bar { display: block; height: 6px; border-radius: var(--radius-pill); background: var(--surface-muted); overflow: hidden; }
  .share-bar i { display: block; height: 100%; border-radius: inherit; background: var(--accent); }
  .statement { display: flex; align-items: center; gap: 10px; color: var(--text-body); font-size: 13.5px; line-height: 1.5; overflow-wrap: anywhere; }
  .statement span { min-width: 0; }
  .change { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); }
  dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 6px 12px; flex: 1 0 calc(100% - 46px); min-width: 0; }
  .change > :global(.tt) { align-self: flex-start; }
  .change .more { margin-left: 46px; }
  dt { padding-top: 2px; color: var(--text-faint); font-size: 11px; letter-spacing: 0.06em; text-transform: uppercase; }
  dd { color: var(--text-strong); line-height: 1.45; overflow-wrap: anywhere; }
  dd s { color: var(--text-muted); }
  .more { display: inline-flex; align-items: center; gap: 4px; padding: 6px 10px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-raised); color: var(--text-body); font: inherit; font-size: 12.5px; cursor: pointer; }
  .more:hover { background: var(--surface-hover); }
  .more :global(svg) { transition: transform 0.15s; }
  .more[aria-expanded="true"] :global(svg) { transform: rotate(90deg); }
  .meta, .note { color: var(--text-muted); font-size: 12.5px; }
  .note { color: var(--text-faint); line-height: 1.5; }
  .cite { display: grid; gap: 8px; flex: 1 0 100%; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-well); }
  blockquote { margin: 0; color: var(--text-body); font-size: 13.5px; line-height: 1.5; overflow-wrap: anywhere; }
  .gone { color: var(--text-muted); font-size: 12.5px; }
  .where { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; font-size: 12px; color: var(--text-muted); }
  .where a { display: inline-flex; align-items: center; gap: 4px; color: var(--text-body); text-decoration-color: var(--link-line); }
</style>
