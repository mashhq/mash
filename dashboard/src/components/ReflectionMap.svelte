<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import { completeClusterCharts, mapChats } from "../lib/clusterMap";
import { stableRead } from "../lib/queries";
import type { ReflectionWriteup } from "../lib/reflection";
import { type MonthSources, monthThemes, topicMap } from "../lib/reflectionCharts";
import type { Period } from "../lib/reflectionPeriod";
import { onSeen } from "../lib/seen";
import { defaultThemePresentation } from "../lib/themeControls";
import { chartRows } from "../lib/themeGroups";
import { presentThemes } from "../lib/themePresentation";
import { runThemes } from "../lib/themes";
import ClusterMap from "./ClusterMap.svelte";
import QueryError from "./QueryError.svelte";

// The month's chats on the Themes map of related chats, each placed by what
// it is about. With a writeup, a chat takes the colour of the topic that
// names it and a chat in no topic stays neutral; before one, the map keeps
// the groups it found itself. Finding the places reads the month's dialogue
// in the Insights runtime, so it starts only once the reader nears it.
let {
  period,
  sources,
  topics = null,
  lazy = true,
}: {
  period: Period;
  sources: MonthSources;
  /** The writeup's topics, in the order the page lists them; null before it is written. */
  topics?: readonly ReflectionWriteup["topics"][number][] | null;
  lazy?: boolean;
} = $props();
let seen = $state(untrack(() => !lazy));
const options = $derived(monthThemes(period, sources, "clusters"));
const analysis = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "reflection-map", options],
  enabled: seen,
  retry: false,
  queryFn: ({ signal }: { signal: AbortSignal }) => runThemes(options, signal),
}));
const grouped = $derived(
  analysis.data
    ? topics
      ? topicMap(analysis.data, topics)
      : completeClusterCharts(analysis.data)
    : null,
);
const shown = $derived(
  grouped ? presentThemes(grouped, { ...defaultThemePresentation(), show_ungrouped: true }) : null,
);
const chart = $derived(shown?.charts.map);
const chats = $derived(grouped && chart ? mapChats(grouped, chartRows(chart)) : new Map());
// The map's colours, in the order ClusterMap and the chart give them.
const colors = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
  "var(--chart-7)",
  "var(--chart-8)",
];
const key = $derived(
  shown
    ? [
        ...shown.summaries.map((summary, index) => ({
          label: summary.label,
          color: colors[index % colors.length] ?? "var(--text-faint)",
        })),
        ...(shown.ungrouped_count
          ? [{ label: topics ? "In no topic" : "Ungrouped", color: "var(--text-faint)" }]
          : []),
      ]
    : [],
);
</script>

<figure class="month-map" {@attach onSeen(() => (seen = true))}>
  <figcaption>{topics ? "Your chats placed by what they are about, coloured by topic" : "Your chats placed by what they are about, in the groups Mash found"}</figcaption>
  <QueryError title="Could not place this month's chats" query={analysis} />
  {#if analysis.isFetching && !analysis.data}
    <div class="running" role="status"><strong>Finding related chats…</strong><p>Reading the selected dialogue on this machine.</p></div>
  {:else if chart}
    <ClusterMap {chart} {chats} unit="chat" title="Your month's chats" />
    {#if key.length && chart.rows.length}
      <ul class="key" aria-label="Map key">{#each key as item (item.label)}<li><i style:background={item.color}></i>{item.label}</li>{/each}</ul>
    {/if}
  {:else if analysis.data}
    <p class="empty">No map of this month's chats.</p>
  {:else if !analysis.error}
    <div class="waiting" aria-hidden="true"></div>
  {/if}
</figure>

<style>
  .month-map { display: grid; gap: 10px; margin: 0; min-width: 0; }
  figcaption { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .running { display: grid; gap: 4px; place-content: center; min-height: 240px; padding: 16px; border-radius: var(--radius-4); background: var(--surface-well); text-align: center; }
  .running strong { color: var(--text-strong); font-size: 13.5px; }
  .running p, .empty { margin: 0; color: var(--text-muted); font-size: 12.5px; }
  .waiting { min-height: 240px; border-radius: var(--radius-4); background: var(--surface-well); }
  .key { display: flex; flex-wrap: wrap; gap: 6px 14px; margin: 0; padding: 0; list-style: none; color: var(--text-muted); font-size: 12px; }
  .key li { display: flex; align-items: center; gap: 6px; min-width: 0; overflow-wrap: anywhere; }
  .key i { flex: none; width: 8px; height: 8px; border-radius: var(--radius-round); }
</style>
