<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { untrack } from "svelte";
import { runInsight } from "../lib/insights";
import { stableRead } from "../lib/queries";
import {
  activityPoints,
  activityQuery,
  activitySpec,
  type MonthSources,
} from "../lib/reflectionCharts";
import type { Period } from "../lib/reflectionPeriod";
import { onSeen } from "../lib/seen";
import InsightChart from "./InsightChart.svelte";
import QueryError from "./QueryError.svelte";

// When in the week the month's prompts were typed: the Insights heatmap of
// weekday by hour, in the period's own time zone, over the machines the
// month covers. It is read once it nears the screen, after the page's text.
let {
  period,
  sources,
  lazy = true,
}: { period: Period; sources: MonthSources; lazy?: boolean } = $props();
let seen = $state(untrack(() => !lazy));
const activity = createQuery(() => ({
  ...stableRead,
  queryKey: [
    "insights",
    "reflection-activity",
    period.start,
    period.end,
    period.timeZone,
    sources?.map((source) => source.node) ?? null,
  ],
  enabled: seen,
  retry: false,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    runInsight(activityQuery(period, sources), signal),
}));
const points = $derived(activity.data ? activityPoints(activity.data) : []);
const total = $derived(points.reduce((sum, point) => sum + point.value, 0));
const spec = $derived(points.length ? activitySpec(points) : null);
</script>

<figure class="month-activity" {@attach onSeen(() => (seen = true))}>
  <figcaption>Prompts you typed, by weekday and hour, in {period.timeZone.replaceAll("_", " ")} time</figcaption>
  <QueryError title="Could not read when you prompted" query={activity} />
  {#if activity.data}
    {#if total === 0}<p class="empty">No prompts in this period.</p>
    {:else}<InsightChart title="Prompts by weekday and hour" {spec} {points} kind="heatmap" height={190} showLegend={false} />{/if}
  {:else if !activity.error}
    <div class="waiting" aria-hidden="true"></div>
  {/if}
</figure>

<style>
  .month-activity { display: grid; gap: 10px; margin: 0; min-width: 0; }
  figcaption { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  .empty { margin: 0; color: var(--text-faint); font-size: 12.5px; }
  .waiting { min-height: 190px; border-radius: var(--radius-4); background: var(--surface-well); }
</style>
