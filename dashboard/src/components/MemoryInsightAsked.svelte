<script lang="ts">
import { type AskedChart, agentLabel, shortStatement } from "../lib/memoryInsights";
import ChartView from "./ChartView.svelte";
import MemoryInsightRecords from "./MemoryInsightRecords.svelte";

// "What agents asked for": the records agents asked Mash for most, each bar
// split by the agent that asked, over what the usage log holds. Mash's
// plugin showing a record unasked is not asking, and is said beside it.
// Choosing a bar opens its record; the records never asked for are one line.
let {
  chart,
  timeZone,
  opened = null,
}: {
  chart: AskedChart;
  timeZone: string;
  /** What is listed at first: a record's key, or "never"; for stories. */
  opened?: string | null;
} = $props();
let chosen = $state<string | null>(null);
$effect(() => {
  chosen = opened;
});
const statements = $derived(new Map(chart.top.map((item) => [item.record.key, item])));
const listed = $derived(
  chosen === "never" ? chart.never : chart.top.filter((item) => item.record.key === chosen),
);
const plural = (count: number, one: string, many = `${one}s`) =>
  `${count.toLocaleString()} ${count === 1 ? one : many}`;
</script>

<section class="panel" aria-labelledby="memory-asked">
  <header>
    <h3 id="memory-asked">What agents asked for</h3>
    <p>Times an agent asked Ragabond for memory and got the record back, by agent.</p>
  </header>
  {#if chart.top.length}
    <ChartView
      kind="stacked_bar"
      title="Times each record was asked for, by agent"
      points={chart.points}
      categories={chart.top.map((item) => item.record.key)}
      categoryLabel={(key) => shortStatement(statements.get(key)?.record.statement ?? key)}
      seriesLabel={agentLabel}
      valueTitle="Times asked for"
      horizontal
      integer
      height={Math.max(150, chart.top.length * 38 + 70)}
      onselect={(row) => { chosen = chart.points.find((point) => point.row === row)?.label ?? null; }}
    />
    {#if chart.more}<p class="note">{plural(chart.more, "more record was", "more records were")} asked for less often and {chart.more === 1 ? "has" : "have"} no bar.</p>{/if}
  {:else}
    <p class="quiet">No agent has asked for a record yet.</p>
  {/if}
  {#if chart.shownTotal}<p class="note">Ragabond's plugin also showed records to agents unasked {plural(chart.shownTotal, "time")}, at the start of a session or beside a file. That is not counted as asking.</p>{/if}
  {#if chart.never.length}
    <button class="never" type="button" aria-expanded={chosen === "never"} onclick={() => (chosen = chosen === "never" ? null : "never")}>
      <span><b>Never asked for</b><span>Records in use that no agent has asked for</span></span>
      <strong>{chart.never.length.toLocaleString()}</strong>
    </button>
  {/if}
  {#if listed.length}
    <MemoryInsightRecords title={chosen === "never" ? "Never asked for" : "The record behind this bar"} items={listed} {timeZone} reads={chosen !== "never"} />
  {/if}
</section>

<style>
  .panel { min-width: 0; padding: 22px 24px 18px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); }
  header { margin-bottom: 18px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 15px; font-weight: 600; }
  p { margin: 5px 0 0; max-width: 72ch; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .note { margin-top: 12px; }
  .quiet { margin: 0; }
  .never { display: flex; align-items: center; justify-content: space-between; gap: 16px; width: 100%; margin-top: 14px; padding: 10px 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); color: var(--text-muted); font: inherit; font-size: 12px; text-align: left; cursor: pointer; }
  .never:hover { background: var(--surface-hover); }
  .never > span { display: grid; gap: 2px; }
  .never b { color: var(--text-strong); font-size: 13.5px; font-weight: var(--weight-label); }
  .never strong { color: var(--text-strong); font-size: 15px; font-variant-numeric: tabular-nums; }
  @media (max-width: 480px) { .panel { padding: 18px 14px 14px; } }
</style>
