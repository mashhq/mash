<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { reportAction, type SavedReport } from "../lib/insightReports";
import type { InsightQuery } from "../lib/insights";

let {
  query,
  existing,
  onsaved,
  onclose,
}: {
  query: InsightQuery;
  existing?: SavedReport;
  onsaved: (report: SavedReport) => void;
  onclose: () => void;
} = $props();
let name = $state("");
let collection = $state("My reports");
let mode = $state("parameters");
let days = $state(30);
let start = $state("");
let end = $state("");
let zone = $state("UTC");
// A new report counts its dates in the home time zone, as Your month does,
// until the reader names another.
const home = createQuery(() => homeTimeZoneOptions);
let zoneChosen = false;
$effect(() => {
  if (!existing && !zoneChosen && home.data) zone = home.data;
});
let busy = $state(false);
let showLegend = $state(true);
let refreshOnOpen = $state(false);
let failure = $state("");
let initialized = false;
$effect(() => {
  if (initialized) return;
  initialized = true;
  name = existing?.definition.name ?? query.chart?.title ?? "My analysis";
  collection = existing?.definition.collection ?? "My reports";
  zone = existing?.definition.time_zone ?? home.data ?? "UTC";
  showLegend = existing?.definition.show_legend ?? true;
  refreshOnOpen = existing?.definition.refresh === "on_open";
  const period = existing?.definition.period;
  mode = period?.mode ?? "parameters";
  if (period?.mode === "fixed") {
    start = period.start;
    end = period.end;
  } else {
    start = String(query.parameters.from ?? "").slice(0, 10);
    end = String(query.parameters.to ?? "").slice(0, 10);
  }
  if (period?.mode === "rolling") days = period.days;
});
async function save(): Promise<void> {
  busy = true;
  failure = "";
  try {
    const selection =
      query.selection === undefined ? existing?.definition.selection : query.selection;
    const reports = await reportAction(
      {
        action: "save",
        ...(existing ? { id: existing.id, expected_revision: existing.revision } : {}),
        definition: {
          ...((query.nodes ?? existing?.definition.nodes)
            ? { nodes: query.nodes ?? existing?.definition.nodes ?? [] }
            : {}),
          ...(selection === undefined ? {} : { selection }),
          name,
          collection,
          sql: query.sql,
          parameters: query.parameters,
          period:
            mode === "rolling"
              ? { mode: "rolling", days }
              : mode === "fixed"
                ? { mode: "fixed", start, end }
                : null,
          time_zone: zone,
          chart: query.chart ?? null,
          show_legend: showLegend,
          refresh: refreshOnOpen ? "on_open" : "manual",
        },
      },
      AbortSignal.timeout(30_000),
    );
    const saved = reports[0];
    if (!saved) throw new Error("Mash did not return the saved report.");
    onsaved(saved);
  } catch (error) {
    failure = error instanceof Error ? error.message : "Could not save this report.";
  } finally {
    busy = false;
  }
}
</script>

<Dialog.Root open onOpenChange={(open) => { if (!open && !busy) onclose(); }}>
  <Dialog.Content class="h-fit w-[min(520px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}>
    <header><Dialog.Title>{existing ? "Edit report" : "Save report"}</Dialog.Title><button class="btn icon" type="button" aria-label="Close save report" disabled={busy} onclick={onclose}><Icon icon={XIcon} size={16} /></button></header>
    <form onsubmit={(event) => { event.preventDefault(); void save(); }}>
      <label>Name<input bind:value={name} required maxlength="160" /></label>
      <label>Collection<input bind:value={collection} required maxlength="160" /></label>
      <div class="period"><span>Date range</span><ToggleGroup.Root type="single" value={mode} onValueChange={(value) => { if (value) mode = value; }} aria-label="Report date range"><ToggleGroup.Item value="parameters">As queried</ToggleGroup.Item><ToggleGroup.Item value="fixed">Fixed</ToggleGroup.Item><ToggleGroup.Item value="rolling">Rolling</ToggleGroup.Item></ToggleGroup.Root></div>
      {#if mode === "rolling"}<label>Last days<input type="number" min="1" max="36500" bind:value={days} required /></label>{/if}
      {#if mode === "fixed"}<div class="dates"><label>From<input type="date" bind:value={start} required /></label><label>Before<input type="date" bind:value={end} required /></label></div>{/if}
      {#if mode !== "parameters"}<label>Time zone<input bind:value={zone} oninput={() => (zoneChosen = true)} required placeholder="Europe/Berlin" /></label><p>The date range supplies the query’s $from and $to parameters. The end is exclusive.</p>{/if}
      <label class="option"><span>Show chart legend</span><Switch bind:checked={showLegend} /></label>
      <label class="option"><span>Refresh when opening</span><Switch bind:checked={refreshOnOpen} /></label>
      <p>Source changes clear displayed results. You can refresh a report at any time.</p>
      {#if failure}<p role="alert">{failure}</p>{/if}
      <button class="btn p" type="submit" disabled={busy}>{busy ? "Saving…" : "Save report"}</button>
    </form>
  </Dialog.Content>
</Dialog.Root>

<style>
  .option { display: flex; flex-direction: row; justify-content: space-between; align-items: center; }
  header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 20px; }
  form { display: grid; gap: 16px; }
  label { display: flex; flex-direction: column; gap: 6px; font-size: 12px; color: var(--text-muted); }
  input { padding: 10px 12px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); font: inherit; min-width: 0; color-scheme: dark; }
  p, .period > span { font-size: 12px; color: var(--text-muted); line-height: 1.6; margin: 0; }
  .period { display: grid; gap: 8px; }
  .dates { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
</style>
