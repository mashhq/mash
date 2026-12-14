<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { runBuilder } from "../lib/insightBuilder";
import type { InsightFilters } from "../lib/insightQueries";
import { onChange } from "../lib/live";
import { catalogOptions, stableRead } from "../lib/queries";
import { scope } from "../lib/scope.svelte";
import {
  type UsageQuestion,
  usageEvidenceQuery,
  usageQuery,
  usageQuestions,
} from "../lib/usageQueries";
import { brushedDays, defaultUsageFilters, validUsageDates } from "../lib/usageState";
import Code from "./Code.svelte";
import InsightTable from "./InsightTable.svelte";
import QueryError from "./QueryError.svelte";
import UsageEvidence from "./UsageEvidence.svelte";
import UsageFilters from "./UsageFilters.svelte";
import UsagePanels from "./UsagePanels.svelte";

// The days of the period, the chart's buckets and its brush are all days in
// this zone; the page is made again when the zone changes.
const { timeZone }: { timeZone: string } = $props();
const client = useQueryClient();
const catalog = createQuery(() => catalogOptions);
let question = $state<UsageQuestion>("usage");
const initialFilters = untrack(() => defaultUsageFilters(timeZone));
let localFilters = $state(initialFilters);
let dateWindow = $state({ since: initialFilters.since, until: initialFilters.until });
let generation = $state(0);
let invalidated = $state(false);
let cancelled = $state(false);
let evidenceOpen = $state(false);
const machineScope = $derived(scope.resolve(catalog.data?.localNode));
const filters = $derived({
  ...localFilters,
  machine: machineScope?.kind === "node" ? machineScope.node : "",
});
const valid = $derived(validUsageDates(filters));
const ready = $derived(valid && machineScope !== null && !invalidated && !cancelled);
const current = $derived(usageQuestions.find((item) => item.id === question));
const main = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "usage", "main", question, filters, timeZone, generation],
  enabled: ready,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    runBuilder(usageQuery(question, filters, timeZone), signal),
}));
const sessions = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "usage", "sessions", filters, timeZone, generation],
  enabled: ready && question === "usage" && main.isSuccess,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    runBuilder(usageQuery("sessions", filters, timeZone), signal),
}));
const evidence = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "usage", "evidence", question, filters, timeZone, generation],
  enabled: ready && evidenceOpen && main.isSuccess,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    runBuilder(usageEvidenceQuery(question, filters, timeZone), signal),
}));
const execution = $derived(!invalidated && !cancelled && !main.isFetching ? main.data : undefined);
const result = $derived(execution?.result);
const sessionResult = $derived(
  result &&
    !sessions.isFetching &&
    sessions.data?.result.provenance.source_revision === result.provenance.source_revision
    ? sessions.data.result
    : undefined,
);
const evidenceResult = $derived(
  result &&
    !evidence.isFetching &&
    evidence.data?.result.provenance.source_revision === result.provenance.source_revision
    ? evidence.data.result
    : undefined,
);
const changedDuringRead = $derived(
  !!result &&
    ((question === "usage" &&
      !sessions.isFetching &&
      sessions.data &&
      sessions.data.result.provenance.source_revision !== result.provenance.source_revision) ||
      (evidenceOpen &&
        !evidence.isFetching &&
        evidence.data &&
        evidence.data.result.provenance.source_revision !== result.provenance.source_revision)),
);
const warnings = $derived([
  ...new Set([
    ...(result?.warnings ?? []),
    ...(sessionResult?.warnings ?? []),
    ...(evidenceResult?.warnings ?? []),
  ]),
]);
const projects = $derived(
  [...new Set((catalog.data?.all ?? []).map((chat) => chat.project).filter(Boolean))].sort(),
);
const machines = $derived(
  [
    ...new Set([
      ...(catalog.data?.all ?? []).map((chat) => chat.machine),
      ...(result?.provenance.sources.map((source) => source.node) ?? []),
    ]),
  ].sort(),
);

function resume(): void {
  invalidated = false;
  cancelled = false;
}
function change(next: InsightFilters, rememberDates = true): void {
  localFilters = next;
  if (rememberDates) dateWindow = { since: next.since, until: next.until };
  scope.choose(next.machine ? { kind: "node", node: next.machine } : { kind: "all" });
  resume();
}
function select(patch: Partial<InsightFilters>): void {
  const keys = Object.keys(patch) as (keyof InsightFilters)[];
  const selected = keys.every((key) => filters[key] === patch[key]);
  const next = { ...filters, ...patch };
  if (selected) {
    for (const key of keys) next[key] = key === "since" || key === "until" ? dateWindow[key] : "";
  }
  change(next, false);
}
function brush(range: readonly [string, string] | null): void {
  const dates = range ? brushedDays(range, filters) : dateWindow;
  if (!dates || (dates.since === filters.since && dates.until === filters.until)) return;
  localFilters = { ...localFilters, ...dates };
  resume();
}
function refresh(): void {
  resume();
  generation += 1;
}
function cancel(): void {
  cancelled = true;
  void client.cancelQueries({ queryKey: ["insights", "usage"] });
}
$effect(() =>
  onChange((event) => {
    if (filters.machine && event.node !== null && event.node !== filters.machine) return;
    invalidated = true;
    void client.cancelQueries({ queryKey: ["insights", "usage"] });
    client.removeQueries({ queryKey: ["insights", "usage"] });
  }),
);
</script>

<section class="usage" aria-label="Agent usage">
  <UsageFilters
    {question}
    {filters}
    {timeZone}
    {projects}
    {machines}
    onchange={change}
    onquestion={(next) => { question = next; resume(); }}
    onreset={() => change(defaultUsageFilters(timeZone))}
  />
  <div class="intro">
    <p>{current?.description}</p>
    <button class="btn icon" type="button" aria-label="Refresh" title="Refresh" disabled={main.isFetching} onclick={refresh}>
      <Icon icon={ArrowClockwiseIcon} size={16} />
    </button>
  </div>
  <QueryError title="Could not read machines and projects" query={catalog} />
  {#if machineScope === null && catalog.isFetching}<p role="status">Finding this machine…</p>{/if}
  {#if !valid}<p role="alert">Choose a valid date range, with From on or before Through.</p>{/if}
  {#if invalidated}<p role="status">History changed. Refresh to see the current results.</p>{/if}
  {#if cancelled}<p role="status">Analysis cancelled. Refresh to run it again.</p>{/if}
  <QueryError title="Could not read agent usage" query={main} />
  {#if main.isFetching}<div class="loading" role="status">Reading your history…<button class="btn sm" type="button" onclick={cancel}>Cancel</button></div>{/if}
  {#if result}
    {#if result.truncated}<p role="alert">This selection exceeds the chart's row limit. Choose fewer days, one agent, or one machine to see complete totals.</p>
    {:else}<UsagePanels {question} {result} sessions={sessionResult?.truncated ? undefined : sessionResult} onfilter={select} onbrush={brush} />{/if}
    {#if question === "usage"}
      <QueryError title="Could not read session durations" query={sessions} />
      {#if sessions.isFetching}<p role="status">Reading session durations…</p>{/if}
      {#if sessionResult?.truncated}<p role="alert">Session results exceed the row limit. Narrow the date range or choose an agent.</p>{/if}
    {/if}
    {#if changedDuringRead}<p role="status">History changed while these charts loaded. Refresh to bring the remaining results up to date.</p>{/if}
    {#if result.provenance.sources.some((source) => source.coverage !== "complete")}<p class="notice">Some machines have incomplete or unknown indexed history. These charts describe the available records.</p>{/if}
    {#if result.provenance.excluded_undated_messages}<p class="notice">{result.provenance.excluded_undated_messages.toLocaleString()} messages have no date and are excluded from this period.</p>{/if}
    {#each warnings as warning (warning)}<p class="notice">{warning}</p>{/each}
    <section class="evidence" aria-label="Matching conversations">
      <header><div><h3>Matching conversations</h3><p>Latest 100 conversations contributing to this view.</p></div><button class="btn" type="button" aria-expanded={evidenceOpen} onclick={() => evidenceOpen = !evidenceOpen}>{evidenceOpen ? "Hide conversations" : "Show conversations"}</button></header>
      {#if evidenceOpen}
        <QueryError title="Could not read matching conversations" query={evidence} />
        {#if evidence.isFetching}<p role="status">Reading conversations…</p>{:else if evidenceResult}<UsageEvidence result={evidenceResult} />{/if}
      {/if}
    </section>
    <details class="details">
      <summary>Data and query</summary>
      <p>Refreshed {new Date(result.provenance.executed_at).toLocaleString()}</p>
      {#if execution}
        <p>Total {execution.timing_ms.total.toLocaleString()} ms · queue {execution.timing_ms.queue.toLocaleString()} ms · database {execution.timing_ms.database.toLocaleString()} ms</p>
        {#if execution.advice.length}
          <h3>Static query advice</h3>
          <ul>{#each execution.advice as advice}<li>{advice.message}</li>{/each}</ul>
        {/if}
      {/if}
      <ul>{#each result.provenance.sources as source (source.id)}<li>{source.node} · {source.coverage} coverage · revision {source.revision}</li>{/each}</ul>
      <InsightTable {result} />
      <h3>Selection</h3><Code language="json" text={JSON.stringify(result.provenance.scope ?? usageQuery(question, filters, timeZone).selection, null, 2)} class="usage-code" />
      <h3>SQL</h3><Code language="sql" text={result.provenance.sql} class="usage-code" />
      <h3>Parameters</h3><Code language="json" text={JSON.stringify(result.provenance.parameters, null, 2)} class="usage-code" />
    </details>
  {/if}
</section>

<style>
  .usage { display: grid; gap: 20px; min-width: 0; }
  .intro, header { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 12px; }
  h3 { font-size: 16px; margin: 0; }
  p { color: var(--text-muted); font-size: 13px; line-height: 1.6; margin: 6px 0 0; }
  .intro { flex-wrap: nowrap; }
  .intro p { max-width: 680px; margin: 0; }
  .intro button { flex-shrink: 0; }
  .loading { display: flex; align-items: center; justify-content: center; gap: 16px; min-height: 260px; color: var(--text-muted); }
  .notice { padding: 12px; background: var(--surface-muted); border-radius: var(--radius-3); }
  .evidence { border-top: var(--border-divider); padding-top: 20px; }
  .details { color: var(--text-muted); font-size: 12px; }
  .details h3 { margin-top: 20px; font-size: 13px; }
  summary { cursor: pointer; }
  :global(.usage-code) { background: var(--surface-well); padding: 12px; overflow: auto; font: 12px/1.6 var(--type-mono); }
  li { margin: 8px 0; overflow-wrap: anywhere; }
  @media (max-width: 600px) { .usage { gap: 12px; } }
</style>
