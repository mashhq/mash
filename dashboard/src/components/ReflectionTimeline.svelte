<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import { stableRead } from "../lib/queries";
import { type MonthSources, monthThemes } from "../lib/reflectionCharts";
import type { Period } from "../lib/reflectionPeriod";
import { onSeen } from "../lib/seen";
import { defaultThemePresentation } from "../lib/themeControls";
import { runThemes } from "../lib/themes";
import ProjectTimelineChart from "./ProjectTimelineChart.svelte";
import ProjectTimelineList from "./ProjectTimelineList.svelte";
import QueryError from "./QueryError.svelte";

// The month as the Project timeline tab draws it: the phases of work across
// its days and the chats each day. Building it reads the month's dialogue in
// the Insights runtime, which takes a while, so it starts only once the
// reader nears it. A phone lists the phases, as the tab does.
let {
  period,
  sources,
  lazy = true,
}: { period: Period; sources: MonthSources; lazy?: boolean } = $props();
let seen = $state(untrack(() => !lazy));
let selected = $state("");
const phone = new MediaQuery("(max-width: 760px)");
const presentation = defaultThemePresentation();
const options = $derived(monthThemes(period, sources, "timeline"));
const analysis = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "reflection-timeline", options],
  enabled: seen,
  retry: false,
  queryFn: ({ signal }: { signal: AbortSignal }) => runThemes(options, signal),
}));
const timeline = $derived(analysis.data?.phases ?? null);
const start = $derived(Date.parse(period.start));
const end = $derived(Date.parse(period.end));
$effect(() => {
  if (timeline && !timeline.phases.some((phase) => phase.id === selected))
    selected = timeline.phases[0]?.id ?? "";
});
</script>

<figure class="month-timeline" {@attach onSeen(() => (seen = true))}>
  <figcaption>Over the month: phases of work by day, from the Project timeline</figcaption>
  <QueryError title="Could not build this month's timeline" query={analysis} />
  {#if analysis.isFetching && !analysis.data}
    <div class="running" role="status"><strong>Building timeline…</strong><p>Reading the month's dialogue on this machine.</p></div>
  {:else if analysis.data}
    {#if !timeline?.phases.length}
      <p class="empty">No phases found in this month.</p>
    {:else if phone.current}
      <ProjectTimelineList result={analysis.data} {presentation} {selected} {start} {end} markers={false} phase={null} marker={null} onselect={(id) => (selected = id)} onpresentation={() => {}} />
    {:else}
      <ProjectTimelineChart {timeline} {presentation} {selected} {start} {end} markers={false} onselect={(id) => (selected = id)} />
    {/if}
  {:else if !analysis.error}
    <div class="waiting" aria-hidden="true"></div>
  {/if}
</figure>

<style>
  .month-timeline { display: grid; gap: 10px; margin: 0; min-width: 0; }
  figcaption { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .month-timeline :global(.timeline-chart) { padding: 0; }
  .month-timeline :global(.phase-list) { padding: 0; }
  .running { display: grid; gap: 4px; place-content: center; min-height: 160px; padding: 16px; border-radius: var(--radius-4); background: var(--surface-well); text-align: center; }
  .running strong { color: var(--text-strong); font-size: 13.5px; }
  .running p, .empty { margin: 0; color: var(--text-muted); font-size: 12.5px; }
  .waiting { min-height: 160px; border-radius: var(--radius-4); background: var(--surface-well); }
</style>
