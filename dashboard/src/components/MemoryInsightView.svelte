<script lang="ts">
import { ageBins, askedChart, askedRecords, logNote, missChart } from "../lib/memoryInsights";
import type { UsageLog } from "../lib/memoryQueries";
import type { MemoryData } from "../lib/memoryRows";
import { zoneName } from "../lib/zoneDays";
import MemoryInsightAge from "./MemoryInsightAge.svelte";
import MemoryInsightAsked from "./MemoryInsightAsked.svelte";
import MemoryInsightMisses from "./MemoryInsightMisses.svelte";
import MemoryInsightSaved from "./MemoryInsightSaved.svelte";

// The Insights Memory tab: what memory holds and whether agents use it.
// Records saved each week come from the saved records themselves; what agents
// asked for, how long records have been quiet and the recalls that found
// nothing come from the service's usage log, so the page says since when that
// counts, and says so in one line when the service keeps none. It counts
// records and reads: nothing here scores or ranks a person or an agent.
let {
  data,
  log,
  timeZone,
  now,
}: {
  data: MemoryData;
  /** The service's usage log; null when it could not be read. */
  log: UsageLog | null;
  /** The home time zone weeks and dates are counted in. */
  timeZone: string;
  now: number;
} = $props();
const items = $derived(askedRecords(data));
const note = $derived(logNote(log, timeZone));
</script>

<div class="memory">
  <header>
    <h2>What your memory holds</h2>
    <p>How much your agents saved, which records they ask for and which have gone quiet. Weeks and dates are in {zoneName(timeZone)}.</p>
  </header>
  {#if data.truncated}<p class="notice" role="status">There is more memory than this page reads at once, so some counts are short.</p>{/if}
  {#if !data.records.length}
    <p class="line" role="status"><b>Nothing saved yet</b> Records appear here once an agent saves a decision, a preference or a note for you.</p>
  {:else}
    <MemoryInsightSaved {items} {timeZone} />
    {#if note.state === "off"}
      <p class="line" role="status"><b>No usage log</b> {note.text} Turn it on with <code>[usage] record = true</code> in the server's configuration.</p>
    {:else}
      <p class="log" role="note">{note.text}</p>
      <MemoryInsightAsked chart={askedChart(data)} {timeZone} />
      <MemoryInsightAge bins={ageBins(data, log, now)} {timeZone} />
      <MemoryInsightMisses chart={missChart(data.misses)} {timeZone} />
    {/if}
  {/if}
</div>

<style>
  .memory { display: grid; gap: 20px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 22px; letter-spacing: -0.02em; }
  p { margin: 6px 0 0; color: var(--text-muted); font-size: 13px; line-height: 1.6; }
  .log { margin: 0; font-size: 12px; }
  .notice { margin: 0; padding: 12px; border-radius: var(--radius-3); background: var(--surface-muted); }
  .line { margin: 0; padding: 12px 16px; border: var(--border-outline); border-radius: var(--radius-4); }
  .line b { margin-right: 8px; color: var(--text-strong); font-weight: var(--weight-label); }
  code { font: 12px var(--type-mono); color: var(--text-body); }
  @media (max-width: 600px) { .memory { gap: 14px; } h2 { font-size: 19px; } }
</style>
