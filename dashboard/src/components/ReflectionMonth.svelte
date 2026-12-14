<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { MashError } from "../lib/api";
import { assistantOptions } from "../lib/assistant";
import { onChange } from "../lib/live";
import { stableRead } from "../lib/queries";
import { factsOptions } from "../lib/reflectionFacts";
import { defaultPeriod, type Period, periodChoices } from "../lib/reflectionPeriod";
import {
  isWritten,
  monthWriting,
  readMonth,
  type SavedDocument,
  startMonth,
} from "../lib/reportDocuments";
import { dayOf } from "../lib/zoneDays";
import QueryError from "./QueryError.svelte";
import ReflectionPeriod from "./ReflectionPeriod.svelte";
import ReflectionView from "./ReflectionView.svelte";
import ReportEditor from "./ReportEditor.svelte";
import ReportReader from "./ReportReader.svelte";
import Skeleton from "./Skeleton.svelte";

let { timeZone }: { timeZone: string } = $props();
const client = useQueryClient();
// The parent recreates the page when the home time zone changes.
// svelte-ignore state_referenced_locally
const choices = periodChoices(Date.now(), timeZone);
let period = $state<Period>(defaultPeriod(choices));
const preset = $derived({
  month: dayOf(Date.parse(period.start), period.timeZone),
  time_zone: period.timeZone,
});
const identity = $derived(`${preset.month}:${preset.time_zone}`);
const reportKey = $derived(["insights", "report-month", identity]);
const writingKey = $derived(["insights", "report-month-writing", identity]);
const report = createQuery(() => ({
  ...stableRead,
  queryKey: reportKey,
  queryFn: ({ signal }: { signal: AbortSignal }) => readMonth(preset, signal),
}));
const assistant = createQuery(() => assistantOptions);
const writing = createQuery(() => ({
  ...stableRead,
  queryKey: writingKey,
  enabled: !!report.data,
  queryFn: ({ signal }: { signal: AbortSignal }) => monthWriting(preset, signal),
  refetchInterval: (query): number | false =>
    query.state.data?.state === "writing" ? 2000 : false,
}));
const runtimeMissing = $derived(
  report.error instanceof MashError && report.error.recommendedAction === "insights install"
    ? report.error.detail
    : "",
);
const facts = createQuery(() => factsOptions(period, runtimeMissing !== ""));
const mashy = $derived(assistant.data?.enabled === true);
let refused = $state("");
let editing = $state(false);
const attempted = new Set<string>();
let observed = "";

$effect(() => {
  if (!report.data || report.isFetching || !mashy || writing.data?.state !== "idle") return;
  if (
    !report.data.data.context.chats.length ||
    report.data.data.sections.some((section) => section.result) ||
    attempted.has(identity)
  )
    return;
  attempted.add(identity);
  const requested = identity;
  const key = writingKey;
  void startMonth(preset)
    .then((status) => {
      client.setQueryData(key, status);
      void client.invalidateQueries({ queryKey: ["insights", "report-writing"] });
    })
    .catch((error) => {
      if (identity === requested)
        refused =
          error instanceof Error
            ? error.message
            : "Could not confirm whether writing started. Check status before generating a section.";
    });
});
$effect(() => {
  const status = writing.data;
  if (!status || status.state === "idle") return;
  const seen = `${identity}:${writing.dataUpdatedAt}`;
  if (observed === seen) return;
  observed = seen;
  void client.invalidateQueries({ queryKey: ["insights", "report-writing"] });
  if (status.state !== "writing") void report.refetch();
});
$effect(() =>
  onChange(() => {
    void client.invalidateQueries({ queryKey: ["insights", "report-month"] });
    void client.invalidateQueries({ queryKey: ["insights", "report-chart"] });
  }),
);
function choose(next: Period) {
  refused = "";
  editing = false;
  period = next;
}
function saved(saved: SavedDocument) {
  void client.invalidateQueries({ queryKey: ["insights", "report-documents"] });
  location.hash = `#/insights?tab=reports&document=${encodeURIComponent(saved.id)}`;
}
</script>

{#if runtimeMissing}
  <ReflectionView {period} {choices} reflection={null} facts={facts.data ?? null} {runtimeMissing} mashy={false} refreshing={facts.isFetching} onperiod={choose} onwrite={() => undefined} onrefresh={() => void facts.refetch()} />
  <QueryError title="Could not count this month" query={facts} />
{:else}
  <div class="month-report">
    <header class="toolbar"><ReflectionPeriod {choices} value={period} onchange={choose} /><button class="btn" type="button" disabled={report.isFetching} onclick={() => void report.refetch()}>Refresh evidence</button>{#if report.data}<button class="btn" type="button" onclick={() => editing = !editing}>{editing ? "Close setup" : "Customize report"}</button>{/if}</header>
    {#if refused}<p role="alert">{refused}</p><button class="btn" type="button" onclick={() => void writing.refetch()}>Check writing status</button>{/if}
    {#if writing.data?.state === "writing"}<p role="status">Writing your month… Each section will appear as it finishes.</p>{/if}
    {#if writing.data?.state === "failed" && report.data?.data.sections.some(section => isWritten(section.kind) && section.result === null)}<p role="alert">{writing.data.reason}</p>{/if}
    <QueryError title="Could not read your month" query={report} />
    <QueryError title="Could not check monthly writing" query={writing} />
    {#if report.data}
      <div class="workspace" class:editing>
        {#if editing}<aside aria-label="Report setup">{#key identity}<ReportEditor initial={report.data.prepared.report.definition} {timeZone} onsave={saved} oncancel={() => editing = false} />{/key}</aside>{/if}
        <div class="reading"><ReportReader page={report.data} {mashy} oncomplete={() => void report.refetch()} /></div>
      </div>
    {:else if report.isPending}<Skeleton rows={5} />{/if}
  </div>
{/if}

<style>
  .month-report, .workspace { display: grid; gap: 24px; min-width: 0; }
  .toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .reading, aside { min-width: 0; }
  aside { padding: 20px; background: var(--surface-well); border: var(--border-outline); border-radius: var(--radius-4); }
  p { color: var(--text-muted); font-size: 13px; }
  @media (max-width: 1099px) { .editing .reading { display: none; } }
  @media (min-width: 1100px) { .editing { grid-template-columns: minmax(320px, 400px) minmax(0, 1fr); align-items: start; } }
</style>
