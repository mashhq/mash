<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { onDestroy } from "svelte";
import * as Dialog from "$lib/components/ui/dialog";
import type { ChartSettings } from "../lib/insightChart";
import {
  previousPeriodParameters,
  type ReportAction,
  reportAction,
  reportListOptions,
  type SavedReport,
} from "../lib/insightReports";
import { type InsightResult, runInsight } from "../lib/insights";
import { onChange } from "../lib/live";
import InsightResultView from "./InsightResult.svelte";
import InsightSave from "./InsightSave.svelte";
import QueryError from "./QueryError.svelte";

let { scope }: { scope: "local" | "shared" } = $props();
const client = useQueryClient();
const reports = createQuery(() => ({
  ...reportListOptions,
  queryKey: [...reportListOptions.queryKey, scope],
  queryFn: ({ signal }: { signal: AbortSignal }) => reportAction({ action: "list" }, signal, scope),
}));
let selected = $state<string | null>(null);
let active = $state<SavedReport | null>(null);
let editing = $state(false);
let deleting = $state(false);
let busy = $state(false);
let failure = $state("");
let invalidated = $state(false);
let compare = $state<InsightResult | null>(null);
let generation = 0;
onDestroy(() => {
  generation += 1;
});
const collections = $derived([
  ...new Set((reports.data ?? []).map((report) => report.definition.collection)),
]);
$effect(() =>
  onChange(() => {
    generation += 1;
    invalidated = true;
    active = null;
    compare = null;
    void client.invalidateQueries({ queryKey: reportListOptions.queryKey });
  }),
);
async function execute(action: ReportAction): Promise<void> {
  const current = generation;
  busy = true;
  failure = "";
  try {
    const response = await reportAction(
      action,
      AbortSignal.timeout(120_000),
      active?.definition.scope ?? scope,
    );
    if (generation !== current) return;
    if (action.action === "delete") {
      selected = null;
      active = null;
      deleting = false;
    } else {
      active = response[0] ?? null;
      selected = active?.id ?? null;
    }
    invalidated = false;
    await client.invalidateQueries({ queryKey: reportListOptions.queryKey });
  } catch (error) {
    failure = error instanceof Error ? error.message : "The report action failed.";
  } finally {
    busy = false;
  }
}
function saveChart(settings: ChartSettings): void {
  if (!active) return;
  active = {
    ...active,
    definition: {
      ...active.definition,
      chart: settings.chart ?? {
        type: settings.kind,
        x: settings.x,
        y: settings.y,
        color: settings.series || null,
      },
    },
  };
  editing = true;
}
async function saved(report: SavedReport): Promise<void> {
  active = report;
  selected = report.id;
  editing = false;
  await client.invalidateQueries({ queryKey: reportListOptions.queryKey });
}
async function comparePrevious(): Promise<void> {
  if (!active?.result) return;
  busy = true;
  failure = "";
  try {
    const current = generation;
    const response = await runInsight(
      {
        sql: active.definition.sql,
        scope: active.definition.scope,
        ...(active.definition.selection === undefined
          ? {}
          : { selection: active.definition.selection }),
        chart: active.definition.chart,
        parameters: previousPeriodParameters(
          active.result.provenance.parameters,
          active.definition.period,
          active.definition.time_zone,
        ),
      },
      AbortSignal.timeout(120_000),
    );
    if (generation === current) compare = response;
  } catch (error) {
    failure = error instanceof Error ? error.message : "Could not compare periods.";
  } finally {
    busy = false;
  }
}
</script>

<QueryError title="Could not read saved reports" query={reports} />
{#if failure}<p role="alert">{failure}</p>{/if}
{#if invalidated}<p class="notice">History changed. Previous results have been cleared. Open a report and refresh it to read the current history.</p>{/if}
{#if reports.isPending}<p role="status">Loading saved reports…</p>
{:else if !reports.data?.length}<section class="empty"><h2>Your useful questions, ready to ask again</h2><p>Save a query from Explore with its chart and date range.</p><a class="btn" href="#/insights?tab=explore">Explore your history</a></section>
{:else}
  <div class="layout">
    <aside aria-label="Saved reports">{#each collections as collection (collection)}<h3>{collection}</h3>{#each reports.data.filter((report) => report.definition.collection === collection) as report (report.id)}<button class:chosen={selected === report.id} type="button" disabled={busy} onclick={() => { compare = null; void execute({ action: "get", id: report.id }); }}><strong>{report.definition.name}</strong><small>{report.definition.period?.mode ?? "Saved parameters"}{report.needs_refresh ? " · Refresh needed" : ""}</small></button>{/each}{/each}</aside>
    <section class="detail">
      {#if active}
        <header><div><h2>{active.definition.name}</h2><p>{active.definition.time_zone} · {active.definition.refresh === "on_open" ? "Refresh on open" : "Manual refresh"}</p></div><div class="actions">
          <button class="btn sm" type="button" disabled={busy} onclick={() => active && void execute({ action: "refresh", id: active.id, expected_revision: active.revision })}>{busy ? "Working…" : "Refresh"}</button>
          <button class="btn sm" type="button" disabled={busy} onclick={() => editing = true}>Edit</button>
          <button class="btn sm" type="button" disabled={busy || !active.result} onclick={() => void comparePrevious()}>{active.definition.period ? "Compare previous period" : "Compare preceding equal duration"}</button>
          <button class="btn sm" type="button" disabled={busy} onclick={() => active && void execute({ action: "duplicate", id: active.id, expected_revision: active.revision, name: `${active.definition.name} copy` })}>Duplicate</button>
          <button class="btn sm" type="button" disabled={busy} onclick={() => deleting = true}>Delete</button>
        </div></header>
        {#if active.needs_refresh || !active.result}<p class="notice">Refresh this report to run its saved query against the current history.</p>
        {:else}<InsightResultView result={active.result} shared={scope === "shared"} showLegend={active.definition.show_legend} onsave={saveChart} />{/if}
        {#if compare}<h3>{active.definition.period ? "Previous period" : "Preceding equal duration"}</h3><InsightResultView result={compare} shared={scope === "shared"} showLegend={active.definition.show_legend} />{/if}
      {:else}<div class="empty"><h2>Choose a report</h2><p>Open its saved definition, then refresh when you need current results.</p></div>{/if}
    </section>
  </div>
{/if}

{#if editing && active}<InsightSave existing={active} query={active.definition} onsaved={(report) => void saved(report)} onclose={() => editing = false} />{/if}
<Dialog.Root bind:open={deleting}><Dialog.Content class="h-fit w-[min(440px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}><Dialog.Title>Delete this saved report?</Dialog.Title><p>The saved report definition will be removed.</p><div class="actions"><button class="btn" type="button" disabled={busy} onclick={() => deleting = false}>Keep report</button><button class="btn p" type="button" disabled={busy} onclick={() => active && void execute({ action: "delete", id: active.id, expected_revision: active.revision })}>Delete report</button></div></Dialog.Content></Dialog.Root>

<style>
  .layout { display: grid; grid-template-columns: 220px minmax(0, 1fr); gap: 24px; }
  aside h3 { font-size: 11px; font-weight: 500; color: var(--text-muted); margin: 16px 0 8px; }
  aside button { display: grid; width: 100%; gap: 6px; padding: 12px; text-align: left; background: none; border: var(--border-outline); border-radius: var(--radius-5); margin-bottom: 6px; color: var(--text-body); }
  aside button:hover, aside button.chosen { background: var(--surface-raised); }
  strong { font-size: 13px; font-weight: 500; } small { font-size: 11px; color: var(--text-muted); }
  .detail { min-width: 0; display: grid; align-content: start; gap: 20px; }
  header, .actions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  header { justify-content: space-between; gap: 16px; }
  h2 { font-size: 18px; margin: 0; }
  p { color: var(--text-muted); font-size: 12px; line-height: 1.6; }
  .empty { padding: 40px 20px; text-align: center; border: var(--border-outline); border-radius: var(--radius-box); }
  .notice { padding: 12px; background: var(--surface-muted); border-radius: var(--radius-4); }
  @media (max-width: 760px) { .layout { grid-template-columns: minmax(0, 1fr); } }
</style>
