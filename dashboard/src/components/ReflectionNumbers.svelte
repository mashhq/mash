<script lang="ts">
import { type Facts, hourLabel, weekdayLabel } from "../lib/reflectionFacts";

// Three numbers Mash counts: the busiest weekday, the hour most prompts were
// sent (or, without the runtime that knows hours, how many), and active days.
let { facts }: { facts: Facts } = $props();
</script>

<section class="nums" aria-label="Three numbers">
  <div><b>{facts.busiestWeekday ? weekdayLabel(facts.busiestWeekday).slice(0, 3) : "None"}</b><small>busiest day</small></div>
  {#if facts.peakHour !== null}<div><b>{hourLabel(facts.peakHour)}</b><small>peak hour</small></div>
  {:else}<div><b>{facts.prompts.toLocaleString()}</b><small>prompts</small></div>{/if}
  <div><b>{facts.daysActive} of {facts.daysInPeriod}</b><small>days active</small></div>
</section>

<style>
  .nums { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px; }
  .nums > div { display: flex; flex-direction: column; gap: 2px; min-width: 0; padding: 12px 14px; border: var(--border-strong); border-radius: var(--radius-7); background: var(--surface-raised); }
  b { font-size: 22px; font-weight: var(--weight-strong); letter-spacing: -0.03em; color: var(--text-strong); white-space: nowrap; }
  small { font-size: 12.5px; color: var(--text-muted); }
  @media (max-width: 420px) { .nums > div { padding: 10px 11px; } b { font-size: 19px; } }
</style>
