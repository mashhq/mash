<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { stableRead } from "../lib/queries";
import {
  generateSection,
  newAttempt,
  type ReportPage,
  sectionNames,
  type WrittenKind,
  writingStatus,
} from "../lib/reportDocuments";
import type { Wire } from "../lib/routes";
import QueryError from "./QueryError.svelte";
import ReportWrittenSection from "./ReportWrittenSection.svelte";

let {
  page,
  id,
  kind,
  result,
  mashy,
  oncomplete,
}: {
  page: ReportPage;
  id: string;
  kind: WrittenKind;
  result: Wire["ReportSectionResult"] | null;
  mashy: boolean;
  oncomplete: () => void;
} = $props();
const client = useQueryClient();
const key = $derived([
  "insights",
  "report-writing",
  page.prepared.report.id,
  page.prepared.report.revision,
  page.prepared.scope_key,
  id,
]);
const writing = createQuery(() => ({
  ...stableRead,
  queryKey: key,
  queryFn: ({ signal }: { signal: AbortSignal }) => writingStatus(page, id, signal),
  refetchInterval: (query): number | false =>
    query.state.data?.state === "writing" ? 2000 : false,
}));
let submitting = $state(false);
let refused = $state("");
// A response lost in transit is ambiguous. Keep its attempt ID so pressing
// the button again can recover the same receipt while the dashboard retains it.
let uncertainAttempt = $state<string | null>(null);
let observedCompletion = $state("");
const busy = $derived(submitting || writing.data?.state === "writing");
const identity = $derived(JSON.stringify(key));
let lastIdentity = "";
$effect(() => {
  if (lastIdentity === identity) return;
  lastIdentity = identity;
  submitting = false;
  refused = "";
  uncertainAttempt = null;
  observedCompletion = "";
});
$effect(() => {
  const status = writing.data;
  if (status?.state === "complete" && observedCompletion !== status.attempt) {
    observedCompletion = status.attempt;
    oncomplete();
  }
});

async function generate(): Promise<void> {
  if (busy) return;
  const requestedIdentity = identity;
  const requestedKey = key;
  const attempt = uncertainAttempt ?? newAttempt();
  uncertainAttempt = attempt;
  submitting = true;
  refused = "";
  try {
    const status = await generateSection(page, id, attempt);
    client.setQueryData(requestedKey, status);
    if (identity === requestedIdentity) uncertainAttempt = null;
  } catch (error) {
    if (identity === requestedIdentity)
      refused =
        error instanceof Error ? error.message : "Could not confirm whether writing started.";
  } finally {
    if (identity === requestedIdentity) submitting = false;
  }
}
</script>

<div class="written-section">
  {#if result}
    <ReportWrittenSection content={result.saved.content} context={page.data.context} />
    <p class="provenance">Written {new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short", timeZone: page.prepared.report.definition.time_zone }).format(new Date(result.saved.provenance.generated_at))} · {result.state === "stale" ? "History has changed since this was written." : "Matches the report’s current evidence."}</p>
  {:else}
    <div class="placeholder"><h2>{sectionNames[kind]}</h2><p>This section has not been written for this scope and period.</p></div>
  {/if}
  <div class="writing-controls">
    {#if busy}<p role="status">Writing {sectionNames[kind].toLowerCase()}… You can keep reading.</p>{/if}
    {#if writing.data?.state === "failed"}<p role="alert">{writing.data.reason}</p>{/if}
    {#if refused}<p role="alert">{refused} Check the status before resubmitting. The same attempt ID is reused, but a dashboard restart clears its receipt and may let it start again.</p>{/if}
    <QueryError title="Could not check this section’s writing" query={writing} />
    <button type="button" class="btn" disabled={!mashy || busy || writing.isPending || !!writing.error} onclick={() => void generate()}>
      {uncertainAttempt ? "Resubmit same attempt" : writing.data?.state === "failed" ? "Retry this section" : result ? "Rewrite this section" : "Generate this section"}
    </button>
    {#if refused || writing.error}<button type="button" class="btn" disabled={writing.isFetching} onclick={() => void writing.refetch()}>Check status</button>{/if}
    {#if !mashy}<p><a href="#/settings?section=assistant">Set up Bondito</a> to write this section.</p>{/if}
  </div>
</div>

<style>
  .written-section { display: grid; gap: 10px; min-width: 0; }
  .placeholder { display: grid; gap: 8px; padding: 20px; border: 1px dashed var(--line-outline); border-radius: var(--radius-4); }
  h2 { margin: 0; color: var(--text-strong); font-size: 15px; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .provenance { padding-inline: 4px; }
  .writing-controls { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .writing-controls p { flex-basis: 100%; }
</style>
