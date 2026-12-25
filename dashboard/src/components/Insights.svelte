<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import ArrowRightIcon from "phosphor-svelte/lib/ArrowRightIcon";
import ChartBarIcon from "phosphor-svelte/lib/ChartBarIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { specFromSettings } from "../lib/chartView";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import type { InstructionEvidence } from "../lib/insightActions";
import type { ChartSettings } from "../lib/insightChart";
import {
  builtInQuery,
  defaultInsightFilters,
  evidenceQuery,
  repeatedEvidenceQuery,
  reportKinds,
} from "../lib/insightQueries";
import { reportListOptions } from "../lib/insightReports";
import {
  type InsightQuery,
  type InsightResult,
  insightStatusOptions,
  queryMistake,
  runInsight,
  type Scalar,
} from "../lib/insights";
import { onChange } from "../lib/live";
import { stableRead } from "../lib/queries";
import { addDays, dayOf } from "../lib/zoneDays";
import InsightActions from "./InsightActions.svelte";
import InsightEditor from "./InsightEditor.svelte";
import InsightFilters from "./InsightFilters.svelte";
import InsightInterpret from "./InsightInterpret.svelte";
import InsightReports from "./InsightReports.svelte";
import InsightResultView from "./InsightResult.svelte";
import InsightSave from "./InsightSave.svelte";
import InsightsMemory from "./InsightsMemory.svelte";
import InsightTable from "./InsightTable.svelte";
import QueryError from "./QueryError.svelte";
import Reflection from "./Reflection.svelte";
import ReportDocuments from "./ReportDocuments.svelte";
import Skeleton from "./Skeleton.svelte";
import Themes from "./StoredTopics.svelte";
import Usage from "./Usage.svelte";

let { params }: { params: string } = $props();
const client = useQueryClient();
const status = createQuery(() => insightStatusOptions);
// Every tab counts days in the home time zone the machine's configuration
// names, as Your month does, never the browser's. When it cannot be read
// they say so and count in UTC, labelled.
const home = createQuery(() => homeTimeZoneOptions);
const timeZone = $derived(home.data ?? "UTC");
// Insights opens on "Your month"; the other pages follow it in one row.
// A report link without a tab still opens the overview it belongs to.
const tab = $derived(
  new URLSearchParams(params).get("tab") ??
    (new URLSearchParams(params).has("report") ? "overview" : "month"),
);
const pages = [
  { id: "reports", label: "Reports", href: "#/insights?tab=reports" },
  { id: "memory", label: "Memory", href: "#/insights?tab=memory" },
  { id: "overview", label: "Overview", href: "#/insights?tab=overview" },
  { id: "usage", label: "Usage", href: "#/insights?tab=usage" },
  { id: "explore", label: "Explore", href: "#/insights?tab=explore" },
  { id: "themes", label: "Themes", href: "#/insights?tab=themes" },
  { id: "timeline", label: "Project timeline", href: "#/insights?tab=timeline" },
  { id: "saved", label: "Saved charts", href: "#/insights?tab=saved" },
] as const;
// On a phone the tabs scroll sideways; keep the current one in view.
let tabs = $state<HTMLElement>();
$effect(() => {
  void tab;
  const current = tabs?.querySelector<HTMLElement>("[aria-current]");
  if (!tabs || !current) return;
  const shown = tabs.getBoundingClientRect();
  const place = current.getBoundingClientRect();
  if (place.left < shown.left || place.right > shown.right)
    tabs.scrollLeft += place.left - shown.left - 16;
});
const report = $derived(new URLSearchParams(params).get("report") ?? "activity");
const reportInfo = $derived(reportKinds.find((item) => item.id === report));
let filters = $state(defaultInsightFilters("UTC"));
// From and Through start as the last ninety days in the home zone once it is
// known, and again if settings change it.
let filtersZone = "";
$effect(() => {
  if (home.isPending || filtersZone === timeZone) return;
  filtersZone = timeZone;
  filters = defaultInsightFilters(timeZone);
});
let submitted = $state<InsightQuery | null>(null);
let requestId = $state(0);
let cancelled = $state(false);
let invalidated = $state(false);
let saving = $state<InsightQuery | null>(null);
let draft = $state<InsightQuery | undefined>();
let savedNotice = $state("");
let loadedReport = $state("");
let evidenceOpen = $state(false);
let evidence = $state<InsightQuery | null>(null);
const result = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "query", submitted, requestId],
  enabled: submitted !== null && status.data?.available === true,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    submitted ? runInsight(submitted, signal) : Promise.reject(new Error("Choose a query.")),
}));
// A query the reader wrote that cannot run is advice under the editor, not a
// failure to retry: running it unchanged fails the same way.
const mistake = $derived(tab === "explore" ? queryMistake(result.error) : undefined);
const evidenceResult = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "evidence", evidence, requestId],
  enabled: evidenceOpen && evidence !== null,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    evidence ? runInsight(evidence, signal) : Promise.reject(new Error("Choose evidence.")),
}));
const instruction = $derived(evidenceResult.data?.provenance.parameters.instruction);
const instructionEvidence = $derived.by((): InstructionEvidence[] => {
  if (!evidenceResult.data || typeof instruction !== "string") return [];
  const columns = evidenceResult.data.columns.map((column) => column.name);
  return evidenceResult.data.rows.flatMap((row) => {
    const source = row[columns.indexOf("source_id")];
    const node = row[columns.indexOf("node_id")];
    const chat = row[columns.indexOf("chat_id")];
    const message = row[columns.indexOf("message_id")];
    return typeof source === "string" &&
      typeof node === "string" &&
      typeof chat === "string" &&
      typeof message === "string"
      ? [{ source_id: source, node, chat_id: chat, message_id: message, quote: instruction }]
      : [];
  });
});
let displayed = $state<InsightResult | null>(null);
$effect(() => {
  if (result.data) displayed = result.data;
});
$effect(() => {
  if (status.data?.available && !home.isPending && tab === "overview" && loadedReport !== report) {
    loadedReport = report;
    displayed = null;
    const query = builtInQuery(report, filters, timeZone);
    submitted = query ? query : null;
    requestId += 1;
  }
});
$effect(() =>
  onChange(() => {
    void client.cancelQueries({ queryKey: ["insights", "query"] });
    displayed = null;
    submitted = null;
    evidence = null;
    evidenceOpen = false;
    invalidated = true;
    client.removeQueries({ queryKey: ["insights", "query"] });
    client.removeQueries({ queryKey: ["insights", "evidence"] });
  }),
);
function run(query: InsightQuery): void {
  cancelled = false;
  invalidated = false;
  submitted = query;
  requestId += 1;
}
function cancel(): void {
  void client.cancelQueries({ queryKey: ["insights", "query"] });
  cancelled = true;
}
function save(settings: ChartSettings): void {
  if (!displayed) return;
  saving = {
    ...(filters.machine ? { nodes: [filters.machine] } : {}),
    sql: displayed.provenance.sql,
    ...(displayed.provenance.scope === undefined ? {} : { selection: displayed.provenance.scope }),
    parameters: displayed.provenance.parameters,
    chart: specFromSettings(settings, displayed.visualization?.title ?? "My analysis"),
  };
}
// The rows a bar counts: its filters, and its week, as days in the zone the
// query counted in.
function showEvidence(row: number): void {
  const parameters = displayed?.provenance.parameters ?? {};
  const zone = typeof parameters.time_zone === "string" ? parameters.time_zone : timeZone;
  // An open end is a far bound (year 1 or 9999), which is no filter at all.
  const day = (value: Scalar | undefined, shift: number) => {
    const instant = Date.parse(String(value));
    return Number.isFinite(instant) && Math.abs(instant) < 2 ** 46
      ? dayOf(instant + shift, zone)
      : "";
  };
  const active = {
    since: day(parameters.from, 0),
    until: day(parameters.to, -1),
    project: String(parameters.project ?? ""),
    agent: String(parameters.agent ?? ""),
    machine: String(parameters.machine ?? ""),
  };
  const cells = displayed?.rows[row];
  const columns = displayed?.columns.map((column) => column.name) ?? [];
  for (const key of ["agent", "project", "machine"] as const) {
    const value = cells?.[columns.indexOf(key)];
    if (typeof value === "string") active[key] = value;
  }
  const week = cells?.[columns.indexOf("week")];
  if (typeof week === "string") {
    active.since = [active.since, week.slice(0, 10)].sort()[1] ?? active.since;
    const end = addDays(week.slice(0, 10), 6);
    active.until = (active.until ? [active.until, end].sort()[0] : end) ?? end;
  }
  const instruction = cells?.[columns.indexOf("instruction")];
  evidence = {
    ...(typeof instruction === "string"
      ? repeatedEvidenceQuery(active, zone, instruction)
      : evidenceQuery(active, zone)),
    ...(filters.machine ? { nodes: [filters.machine] } : {}),
  };
  evidenceOpen = true;
}
</script>

<div class="insights">
  {#if tab !== "themes" && tab !== "timeline" && tab !== "month" && tab !== "memory"}<header class="heading"><div><h1><Icon icon={ChartBarIcon} size={28} />Insights</h1><p>Understand your agent history.</p></div></header>{/if}
  <nav aria-label="Insights pages" bind:this={tabs}><a href="#/insights" aria-current={tab === "month" ? "page" : undefined}>Your month</a>{#each pages as page (page.id)}<a href={page.href} aria-current={tab === page.id ? "page" : undefined}>{page.label}</a>{/each}</nav>
  <QueryError title="Could not check Ragabond Insights" query={status} />
  {#if status.isPending}<p role="status">Checking Ragabond Insights…</p>
  {:else if status.data && !status.data.available}<section class="unavailable"><Icon icon={ChartBarIcon} size={36} /><h2>Insights is unavailable</h2><p>{status.data.message}</p><p><a href="#/settings">Check your Ragabond server connection</a></p><button class="btn" type="button" onclick={() => void status.refetch()}>Check again</button></section>
  {:else if status.data?.available}
    {#if tab === "month"}<Reflection />
    {:else if tab === "reports"}<ReportDocuments {params} {timeZone} />
    {:else if tab === "usage" || tab === "themes" || tab === "timeline" || tab === "memory"}
      {#if home.isPending}<Skeleton rows={5} />
      {:else}
        <QueryError title="Could not read Insights' time zone, so days are counted in UTC" query={home} />
        {#key `${tab} ${timeZone}`}{#if tab === "usage"}<Usage {timeZone} />{:else if tab === "memory"}<InsightsMemory {timeZone} />{:else}<Themes timeline={tab === "timeline"} {timeZone} />{/if}{/key}
      {/if}
    {:else if tab === "saved"}<InsightReports />
    {:else if home.isPending}<Skeleton rows={5} />
    {:else}
      <QueryError title="Could not read Insights' time zone, so days are counted in UTC" query={home} />
      <InsightFilters value={filters} {timeZone} onchange={(value) => filters = value} />
      {#if tab === "explore"}<InsightInterpret kind="sql" {filters} {timeZone} onsql={(sql) => draft = { sql, parameters: {} }} /><InsightEditor {filters} {timeZone} {...draft ? { initial: draft } : {}} {...mistake && !result.isFetching ? { problem: mistake } : {}} running={result.isFetching} onrun={run} oncancel={cancel} />
      {:else}
        <div class="section-heading"><div><h2>{reportInfo?.title ?? "Activity"}</h2><p>{reportInfo?.description}</p></div>{#if builtInQuery(report, filters, timeZone)}<button class="btn" type="button" disabled={result.isFetching} onclick={() => { const query = builtInQuery(report, filters, timeZone); if (query) run(query); }}>{result.isFetching ? "Refreshing…" : "Refresh"}</button>{/if}</div>
        {#if report === "repeated-instructions"}<p>Exact repeated user messages. Review their context before treating them as reusable instructions.</p>{/if}
        {#if report === "open-questions"}<p>Explicit open-question memories with their supporting messages. Project and agent filters use the linked conversations.</p>{/if}
        {#if report === "recurring-problems" || report === "experiments"}{#key report}<InsightInterpret kind={report === "experiments" ? "experiments" : "recurring_problems"} {filters} {timeZone} />{/key}{/if}
      {/if}
      {#if !mistake}<QueryError title="Could not run the analysis" query={result} />{/if}
      {#if result.isFetching}<p role="status">Reading canonical history… <button class="btn sm" type="button" onclick={cancel}>Cancel</button></p>{/if}
      {#if cancelled}<p role="status">Query cancelled. The previous result remains below.</p>{/if}
      {#if invalidated}<p role="status">History changed. Previous results have been cleared. Run the analysis again to read the current history.</p>{/if}
      {#if savedNotice}<p role="status">{savedNotice} <a href="#/insights?tab=saved">Open saved charts</a></p>{/if}
      {#if displayed}<InsightResultView result={displayed} onsave={save} {...tab === "overview" && (report === "activity" || report === "repeated-instructions") ? { onevidence: showEvidence } : {}} />{/if}
      {#if tab === "overview" && (report === "repeated-instructions" || report === "open-questions")}<details><summary>Find related patterns with your model</summary>{#key report}<InsightInterpret kind={report === "repeated-instructions" ? "repeated_instructions" : "open_questions"} {filters} {timeZone} />{/key}</details>{/if}
      {#if tab === "overview"}<section class="reports" aria-label="Charts">{#each reportKinds as item (item.id)}<a href="#/insights?report={item.id}"><h3>{item.title}<Icon icon={ArrowRightIcon} size={16} /></h3><p>{item.description}</p></a>{/each}</section>{/if}
    {/if}
  {/if}
</div>

{#if saving}<InsightSave query={saving} onclose={() => saving = null} onsaved={(report) => { savedNotice = `Saved ${report.definition.name}.`; saving = null; void client.invalidateQueries({ queryKey: reportListOptions.queryKey }); }} />{/if}

<Dialog.Root bind:open={evidenceOpen}><Dialog.Content class="h-fit w-[min(900px,96vw)] max-h-[90vh] overflow-auto p-5" aria-describedby={undefined}><div class="section-heading"><Dialog.Title>Supporting conversations</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close evidence"><Icon icon={XIcon} size={16} /></Dialog.Close></div><QueryError title="Could not read evidence" query={evidenceResult} />{#if evidenceResult.isFetching}<p>Loading conversations…</p>{:else if evidenceResult.data}<InsightTable result={evidenceResult.data} />{#if typeof instruction === "string"}<p>{instruction}</p><InsightActions title="Reusable guidance" {instruction} evidence={instructionEvidence} />{/if}{/if}</Dialog.Content></Dialog.Root>

<style>
  .insights { display: grid; gap: 24px; min-width: 0; padding-bottom: 30px; }
  .heading, .section-heading { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 16px; }
  h1 { display: flex; align-items: center; gap: 10px; font-size: 28px; margin: 0; letter-spacing: -0.035em; }
  h2 { font-size: 18px; margin: 0; }
  p { color: var(--text-muted); font-size: 13px; line-height: 1.6; margin: 6px 0 0; }
  nav { display: flex; gap: 24px; border-bottom: var(--border-divider); overflow-x: auto; }
  nav a { white-space: nowrap; }
  nav a { padding: 10px 0 12px; font-size: 13px; color: var(--text-muted); text-decoration: none; }
  nav a[aria-current] { color: var(--text-strong); border-bottom: 2px solid var(--accent); }
  .unavailable { text-align: center; padding: 60px 24px; border: var(--border-outline); border-radius: var(--radius-box); }
  .unavailable p { max-width: 500px; margin: 12px auto 20px; }
  .reports { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }
  .reports a { display: block; padding: 20px; border: var(--border-outline); border-radius: var(--radius-box); text-decoration: none; background: var(--surface-rail); }
  .reports a:hover { background: var(--surface-raised); }
  h3 { display: flex; align-items: center; justify-content: space-between; font-size: 14px; color: var(--text-strong); margin: 0; }
</style>
