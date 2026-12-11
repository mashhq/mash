<script lang="ts">
import { nativeKind } from "../lib/chartView";
import type { InsightFilters } from "../lib/insightQueries";
import type { InsightResult } from "../lib/insights";
import { questionChart, type UsageChart, usageCharts } from "../lib/usageCharts";
import type { UsageQuestion } from "../lib/usageQueries";
import { dayRange } from "../lib/usageState";
import ChartView from "./ChartView.svelte";
import InsightChart from "./InsightChart.svelte";

let {
  question,
  result,
  sessions,
  onfilter,
  onbrush,
}: {
  question: UsageQuestion;
  result: InsightResult;
  sessions?: InsightResult | undefined;
  onfilter: (patch: Partial<InsightFilters>) => void;
  onbrush?: (range: readonly [number, number] | null) => void;
} = $props();

const usage = $derived(question === "usage" ? usageCharts(result) : null);
const focused = $derived(question === "usage" ? null : questionChart(question, result));
const sessionChart = $derived(sessions ? questionChart("sessions", sessions) : null);

function select(chart: UsageChart, row: number): void {
  const filter = chart.filters[row];
  if (filter && Object.keys(filter).length) onfilter(filter);
}
</script>

{#snippet draw(chart: UsageChart, height: number, legend: boolean, brush = false)}
  {#if nativeKind(chart.kind)}
    <ChartView kind={chart.kind} title={chart.title} points={chart.points} {height} showLegend={legend} {...chart.view} onselect={(row) => select(chart, row)} {...brush ? { onbrush: (range: readonly [string, string] | null) => onbrush?.(range && dayRange(range)) } : {}} />
  {:else}
    <InsightChart title={chart.title} spec={chart.spec} points={chart.points} kind={chart.kind} {height} showLegend={legend} onselect={(row) => select(chart, row)} />
  {/if}
{/snippet}

{#snippet panel(chart: UsageChart, height = 240, legend = true)}
  <section class="panel" aria-label={chart.title}>
    <header><h3>{chart.title}</h3>{#if chart.note}<p>{chart.note}</p>{/if}</header>
    {#if chart.points.length}
      {@render draw(chart, height, legend)}
    {:else}
      <p class="empty">No recorded measurements in this selection.</p>
    {/if}
    {#if chart.unavailable.length}
      <details class="unavailable"><summary>{chart.unavailable.length.toLocaleString()} {chart.unavailable.length === 1 ? "group has" : "groups have"} no measured duration</summary><p>{chart.unavailable.join(", ")}</p></details>
    {/if}
  </section>
{/snippet}

<div class="usage-panels">
  {#if usage}
    <section class="panel timeline" aria-label="Prompts over time">
      <header class="timeline-heading">
        <div><h3>Prompts over time</h3><p>Drag across days to filter this view.</p></div>
        <dl class="totals" aria-label="Usage totals">
          <div><dd>{usage.prompts.toLocaleString()}</dd><dt>prompts</dt></div>
          <div><dd>{usage.agents.toLocaleString()}</dd><dt>agents</dt></div>
          <div><dd>{usage.machines.toLocaleString()}</dd><dt>machines</dt></div>
        </dl>
      </header>
      {#if usage.daily.points.length}
        {@render draw(usage.daily, 260, true, true)}
      {:else}
        <p class="empty">No prompts in this selection.</p>
      {/if}
    </section>
    <div class="comparisons">
      {@render panel(usage.byAgent, 220, false)}
      {@render panel(usage.byMachine, 300)}
      {#if sessionChart}{@render panel(sessionChart, 290)}{/if}
    </div>
  {:else if focused}
    {@render panel(focused, Math.min(540, Math.max(280, focused.points.length * 22)), question !== "responses")}
  {/if}
</div>

<style>
  .usage-panels { display: grid; gap: 20px; min-width: 0; container-type: inline-size; }
  .panel { min-width: 0; padding: 22px 24px 18px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); }
  .panel header { margin-bottom: 20px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 15px; font-weight: 600; }
  p { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  header p { margin: 5px 0 0; max-width: 72ch; }
  .timeline-heading { display: flex; justify-content: space-between; align-items: flex-start; gap: 20px; }
  .totals { display: flex; flex-wrap: wrap; gap: 20px; margin: 0; }
  .totals div { display: flex; align-items: baseline; gap: 5px; }
  .totals dd { margin: 0; color: var(--text-strong); font-size: 19px; font-weight: 600; font-variant-numeric: tabular-nums; }
  .totals dt { color: var(--text-muted); font-size: 12px; }
  .comparisons { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 20px; }
  .comparisons > .panel:nth-child(3) { grid-column: 1 / -1; }
  .empty { display: grid; min-height: 190px; place-content: center; margin: 0; text-align: center; }
  .unavailable { margin: 14px 0 0; color: var(--text-muted); font-size: 12px; overflow-wrap: anywhere; }
  .unavailable summary { cursor: pointer; }
  .unavailable p { max-height: 160px; overflow: auto; }
  @container (min-width: 1060px) {
    .comparisons:has(> .panel:nth-child(3)) { grid-template-columns: repeat(3, minmax(0, 1fr)); }
    .comparisons > .panel:nth-child(3) { grid-column: auto; }
  }
  @media (max-width: 760px) {
    .comparisons { grid-template-columns: minmax(0, 1fr); }
    .timeline-heading { flex-direction: column; gap: 14px; }
  }
  @media (max-width: 480px) {
    .usage-panels, .comparisons { gap: 14px; }
    .panel { padding: 18px 14px 14px; }
    .panel header { margin-bottom: 14px; }
    .totals { gap: 16px; }
    .totals dd { font-size: 17px; }
  }
</style>
