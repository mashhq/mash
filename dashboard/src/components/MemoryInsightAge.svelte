<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import type { AgeBinId, AgeBins } from "../lib/memoryInsights";
import ChartView from "./ChartView.svelte";
import MemoryInsightRecords from "./MemoryInsightRecords.svelte";

// "Since an agent last asked": the records in use, by how long since an agent
// asked for each or the person saved, revised or confirmed it. Choosing a
// group lists its records; the quiet ones wait in the review queue.
let {
  bins,
  timeZone,
  opened = null,
}: {
  bins: AgeBins;
  timeZone: string;
  /** The group listed at first; for stories. */
  opened?: AgeBinId | null;
} = $props();
let chosen = $state<AgeBinId | null>(null);
$effect(() => {
  chosen = opened;
});
const shown = $derived(bins.bins.filter((bin) => bin.records.length > 0));
const listed = $derived(bins.bins.find((bin) => bin.id === chosen));
</script>

<section class="panel" aria-labelledby="memory-age">
  <header>
    <h3 id="memory-age">Since an agent last asked</h3>
    <p>{bins.total.toLocaleString()} {bins.total === 1 ? "record" : "records"} in use, by the last time an agent asked for one or you saved, changed or confirmed it.{bins.covered ? "" : " A record is called quiet once the log covers 90 days."}</p>
  </header>
  {#if shown.length}
    <ChartView
      kind="bar"
      title="Records in use, by how long since an agent asked"
      points={shown.map((bin, row) => ({ label: bin.label, series: "records", value: bin.records.length, row }))}
      valueTitle="Records"
      horizontal
      integer
      showLegend={false}
      height={Math.max(130, shown.length * 40 + 60)}
      onselect={(row) => { chosen = shown[row]?.id ?? null; }}
    />
  {:else}
    <p class="quiet">No record is in use.</p>
  {/if}
  {#if listed?.records.length}
    {#if listed.id === "quiet"}<p class="next"><a href="#/records/review">Review these in Needs you<Icon icon={CaretRightIcon} size={13} /></a></p>{/if}
    <MemoryInsightRecords title={listed.label} items={listed.records} {timeZone} reads />
  {/if}
</section>

<style>
  .panel { min-width: 0; padding: 22px 24px 18px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-raised); }
  header { margin-bottom: 18px; }
  h3 { margin: 0; color: var(--text-strong); font-size: 15px; font-weight: 600; }
  p { margin: 5px 0 0; max-width: 72ch; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .quiet { margin: 0; }
  .next { margin-top: 14px; font-size: 13px; }
  .next a { display: inline-flex; align-items: center; gap: 4px; color: var(--text-body); text-decoration-color: var(--link-line); }
  @media (max-width: 480px) { .panel { padding: 18px 14px 14px; } }
</style>
