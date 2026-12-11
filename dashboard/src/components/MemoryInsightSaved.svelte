<script lang="ts">
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { type Asked, dateLabel, dayLabel, savedChart } from "../lib/memoryInsights";
import { label as kindLabel } from "../lib/records";
import { dayStart } from "../lib/zoneDays";
import ChartView from "./ChartView.svelte";
import MemoryInsightRecords from "./MemoryInsightRecords.svelte";

// "Saved each week": every record by the week it was first saved, in the home
// time zone, coloured by project or by kind. Choosing a week lists its records.
let {
  items,
  timeZone,
  colour = "project",
  week = null,
}: {
  /** Every saved record, with its reads. */
  items: readonly Asked[];
  timeZone: string;
  /** What the bars are coloured by at first. */
  colour?: "project" | "kind";
  /** The week chosen at first, as its Monday; for stories. */
  week?: string | null;
} = $props();
let by = $state<"project" | "kind">("project");
let chosen = $state<string | null>(null);
$effect(() => {
  by = colour;
  chosen = week;
});
const chart = $derived(
  savedChart(
    items.map((item) => item.record),
    by,
    timeZone,
  ),
);
const byKey = $derived(new Map(items.map((item) => [item.record.key, item])));
const listed = $derived(
  chosen === null
    ? []
    : (chart.byWeek.get(chosen) ?? []).flatMap((record) => byKey.get(record.key) ?? []),
);
const sinceDay = $derived(chart.since === null ? null : dayStart(chart.since, timeZone));
</script>

<section class="panel" aria-labelledby="memory-saved">
  <header>
    <div>
      <h3 id="memory-saved">Saved each week</h3>
      <p>{chart.total.toLocaleString()} {chart.total === 1 ? "record" : "records"} saved{sinceDay === null ? "" : ` since ${dateLabel(sinceDay, timeZone)}`}, including ones replaced or withdrawn since.{chart.earlier ? ` The ${chart.weeks.length} latest weeks are drawn; ${chart.earlier.toLocaleString()} were saved before them.` : ""}</p>
    </div>
    <ToggleGroup.Root type="single" aria-label="Colour by" value={by} onValueChange={(next) => { if (next === "project" || next === "kind") by = next; }}>
      <ToggleGroup.Item value="project">Project</ToggleGroup.Item>
      <ToggleGroup.Item value="kind">Kind</ToggleGroup.Item>
    </ToggleGroup.Root>
  </header>
  <ChartView
    kind="stacked_bar"
    title="Records saved each week, by {by}"
    points={chart.points}
    categories={chart.weeks}
    seriesOrder={chart.seriesOrder}
    seriesLabel={(series) => (by === "kind" ? kindLabel(series) : series)}
    categoryLabel={dayLabel}
    categoryTitle="Week starting"
    valueTitle="Records"
    integer
    height={260}
    onselect={(row) => { chosen = chart.points.find((point) => point.row === row)?.label ?? null; }}
  />
  {#if chosen !== null && listed.length}
    <MemoryInsightRecords title="Saved in the week of {dayLabel(chosen)}" items={listed} {timeZone} />
  {:else}
    <p class="hint">Choose a week to see the records saved in it.</p>
  {/if}
</section>

<style>
  .panel { min-width: 0; padding: 22px 24px 18px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); }
  header { display: flex; align-items: flex-start; justify-content: space-between; flex-wrap: wrap; gap: 12px 20px; margin-bottom: 18px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 15px; font-weight: 600; }
  p { margin: 5px 0 0; max-width: 72ch; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .hint { margin-top: 12px; }
  @media (max-width: 480px) { .panel { padding: 18px 14px 14px; } }
</style>
