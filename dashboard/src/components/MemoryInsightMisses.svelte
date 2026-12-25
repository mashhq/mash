<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { type MissChart, missSeries, missTool } from "../lib/memoryInsights";
import { chatHref } from "../lib/route.svelte";
import ChartView from "./ChartView.svelte";

// "Recalls that came back empty": the times an agent, or Mash's plugin for
// it, looked for memory and none applied, by the project it looked in.
// Choosing a project lists those recalls with the chat each was made from.
// The usage log keeps no search words, so none are shown.
let {
  chart,
  timeZone,
  opened = null,
}: {
  chart: MissChart;
  timeZone: string;
  /** The project listed at first; for stories. */
  opened?: string | null;
} = $props();
let chosen = $state<string | null>(null);
$effect(() => {
  chosen = opened;
});
const listed = $derived(chosen === null ? [] : (chart.byProject.get(chosen) ?? []));
const when = (at: number) =>
  new Date(at).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZone,
  });
</script>

{#if chart.total === 0}
  <p class="line" role="status"><b>Recalls that came back empty</b> None: every recall in the usage log found a record.</p>
{:else}
  <section class="panel" aria-labelledby="memory-misses">
    <header>
      <h3 id="memory-misses">Recalls that came back empty</h3>
      <p>{chart.total.toLocaleString()} {chart.total === 1 ? "time" : "times"} an agent, or Ragabond's plugin for it, looked for memory and nothing applied, by the project it looked in. Ragabond keeps no search words.</p>
    </header>
    <ChartView
      kind="stacked_bar"
      title="Recalls that found nothing, by project"
      points={chart.points}
      categories={chart.projects}
      seriesOrder={[missSeries.asked, missSeries.shown]}
      valueTitle="Recalls"
      horizontal
      integer
      height={Math.max(130, chart.projects.length * 38 + 70)}
      onselect={(row) => { chosen = chart.points.find((point) => point.row === row)?.label ?? null; }}
    />
    {#if chosen !== null && listed.length}
      <section class="list" aria-label="Recalls that found nothing in {chosen}">
        <h4>{chosen}: {listed.length.toLocaleString()} {listed.length === 1 ? "recall" : "recalls"} found nothing</h4>
        <ul>
          {#each listed.slice(0, 12) as miss, index (index)}
            <li>
              <span><b>{when(miss.at)}</b><span>{missTool(miss)} · {miss.node}</span></span>
              {#if miss.chat}<a href={chatHref(miss.chat, miss.node)}>Open the chat<Icon icon={CaretRightIcon} size={13} /></a>{/if}
            </li>
          {/each}
        </ul>
        {#if listed.length > 12}<p>The 12 latest are listed.</p>{/if}
      </section>
    {:else}
      <p class="hint">Choose a project to see its recalls and the chats they came from.</p>
    {/if}
  </section>
{/if}

<style>
  .panel { min-width: 0; padding: 22px 24px 18px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); }
  header { margin-bottom: 18px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 15px; font-weight: 600; }
  p { margin: 5px 0 0; max-width: 72ch; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .hint { margin-top: 12px; }
  .line { margin: 0; max-width: none; padding: 12px 16px; border: var(--border-outline); border-radius: var(--radius-4); font-size: 13px; }
  .line b { margin-right: 8px; color: var(--text-strong); font-weight: var(--weight-label); }
  .list { display: grid; gap: 8px; margin-top: 16px; padding-top: 14px; border-top: var(--border-divider); }
  h4 { margin: 0; color: var(--text-strong); font-size: 13px; font-weight: var(--weight-strong); }
  ul { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 6px 16px; padding: 10px 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); font-size: 12px; color: var(--text-muted); }
  li > span { display: grid; gap: 2px; }
  li b { color: var(--text-strong); font-size: 13px; font-weight: var(--weight-label); }
  li a { display: inline-flex; align-items: center; gap: 4px; color: var(--text-body); text-decoration-color: var(--link-line); }
  @media (max-width: 480px) { .panel { padding: 18px 14px 14px; } }
</style>
