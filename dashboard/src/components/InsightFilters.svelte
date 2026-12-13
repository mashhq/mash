<script lang="ts">
import { type InsightFilters } from "../lib/insightQueries";
import { zoneName } from "../lib/zoneDays";

let {
  value,
  timeZone,
  onchange,
  disabled = false,
}: {
  value: InsightFilters;
  /** The home time zone From and Through are days in. */
  timeZone: string;
  onchange: (value: InsightFilters) => void;
  disabled?: boolean;
} = $props();
function change(key: keyof InsightFilters, text: string): void {
  onchange({ ...value, [key]: text });
}
</script>

<fieldset {disabled}>
  <legend class="sr-only">Analysis filters</legend>
  <label>From<input type="date" value={value.since} onchange={(event) => change("since", event.currentTarget.value)} /></label>
  <label>Through<input type="date" value={value.until} onchange={(event) => change("until", event.currentTarget.value)} /></label>
  <label>Project<input placeholder="All projects" value={value.project} onchange={(event) => change("project", event.currentTarget.value)} /></label>
  <label>Agent<input placeholder="All agents, or custom:exporter" value={value.agent} onchange={(event) => change("agent", event.currentTarget.value)} /></label>
  <label>Machine<input placeholder="All machines" value={value.machine} onchange={(event) => change("machine", event.currentTarget.value)} /></label>
  <p>Dates are days in {zoneName(timeZone)}.</p>
</fieldset>

<style>
  fieldset { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); gap: 12px; border: 0; padding: 0; margin: 0; min-width: 0; }
  label { display: flex; flex-direction: column; gap: 6px; min-width: 0; color: var(--text-muted); font-size: 12px; }
  input { width: 100%; min-width: 0; padding: 9px 10px; border: var(--border-strong); border-radius: var(--radius-field); color: var(--text-body); background: var(--surface-field); font: inherit; color-scheme: dark; }
  p { grid-column: 1 / -1; margin: 0; color: var(--text-faint); font-size: 12px; }
  @media (max-width: 900px) { fieldset { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
</style>
