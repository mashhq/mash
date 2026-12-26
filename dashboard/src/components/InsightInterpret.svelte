<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { onDestroy } from "svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { assistantOptions } from "../lib/assistant";
import { type AnalysisKind, type Interpretation, interpretHistory } from "../lib/insightInterpret";
import type { InsightFilters } from "../lib/insightQueries";
import { onChange } from "../lib/live";
import { chatHref } from "../lib/route.svelte";
import ChartView from "./ChartView.svelte";
import Code from "./Code.svelte";
import CommandCopy from "./CommandCopy.svelte";
import InsightActions from "./InsightActions.svelte";

let {
  kind,
  filters,
  timeZone,
  onsql,
}: {
  kind: AnalysisKind;
  filters: InsightFilters;
  /** The home time zone From and Through are days in. */
  timeZone: string;
  onsql?: (sql: string) => void;
} = $props();
const assistant = createQuery(() => assistantOptions);
let question = $state("");
let consent = $state(false);
let result = $state<Interpretation | null>(null);
let failure = $state("");
let busy = $state(false);
let excluded = $state<readonly number[]>([]);
let controller: AbortController | null = null;
let generation = 0;
const prompts: Record<AnalysisKind, string> = {
  sql: "How has my activity changed across agents?",
  repeated_instructions:
    "Which instructions do I repeat to my agents? Group similar instructions with exact supporting evidence.",
  recurring_problems:
    "What problems recur? Distinguish attempted fixes, proposed fixes, and recorded outcomes.",
  open_questions:
    "What questions remain open? Include evidence of any possible resolution and identify uncertainty.",
  experiments:
    "What experiments and measurements are recorded? Preserve units and configuration, and identify incompatible comparisons.",
};
$effect(() => {
  question = prompts[kind];
  result = null;
  excluded = [];
});
$effect(() =>
  onChange(() => {
    generation += 1;
    controller?.abort();
    busy = false;
    result = null;
    failure = "History changed. Run the analysis again to read the current history.";
  }),
);
onDestroy(() => {
  generation += 1;
  controller?.abort();
});
async function analyze(): Promise<void> {
  consent = false;
  busy = true;
  failure = "";
  result = null;
  excluded = [];
  const current = ++generation;
  controller = new AbortController();
  try {
    const response = await interpretHistory(kind, question, filters, timeZone, controller.signal);
    if (generation === current) result = response;
  } catch (error) {
    if (generation === current)
      failure = controller.signal.aborted
        ? "Analysis cancelled. The model service may already have processed the request."
        : error instanceof Error
          ? error.message
          : "Could not analyze this history.";
  } finally {
    if (generation === current) busy = false;
  }
}
function continuation(index: number): string {
  const group = result?.groups[index];
  return group
    ? `${group.title}\n\n${group.summary}\n\nSupporting messages\n${group.evidence.map((item) => `${item.chat_id} / ${item.message_id}\n${item.quote}`).join("\n\n")}`
    : "";
}
</script>

<section class="interpret">
  <h3>{kind === "sql" ? "Ask a question" : "Model-assisted analysis"}</h3>
  <p>{kind === "sql" ? "Draft a query you can inspect, edit, and run." : "Review patterns and supporting conversations with your configured model."}</p>
  {#if assistant.data?.enabled === false}<p>Model assistance is off. Configure Bondito with your own API key to enable it. SQL and the visual query builder work locally.</p>{/if}
  <label for="analysis-question" class="sr-only">Analysis question</label>
  <textarea id="analysis-question" bind:value={question} maxlength="4000" rows="3"></textarea>
  <div class="actions"><button class="btn p" type="button" disabled={busy || !question.trim() || assistant.data?.enabled === false} onclick={() => consent = true}>{busy ? "Analyzing…" : kind === "sql" ? "Draft SQL" : "Review and analyze"}</button>{#if busy}<button class="btn" type="button" onclick={() => controller?.abort()}>Cancel</button>{/if}<a href="#/settings?section=assistant">Model and API key settings</a></div>
  {#if failure}<p role="alert">{failure}</p>{/if}
  {#if result}
    <p class="method">Model-assisted · {result.model} · {result.analyzed} of {result.matched} matched messages{result.truncated ? " · Bounded sample" : ""}</p>
    {#if result.sql}<Code language="sql" text={result.sql} class="insightinterpret-code" /><button class="btn" type="button" onclick={() => result?.sql && onsql?.(result.sql)}>Inspect and edit SQL</button>{/if}
    {#if result.groups.length === 0 && !result.sql}<p>No supported findings were returned for this selection.</p>{/if}
    {#each result.groups as group, index (index)}
      {#if !excluded.includes(index)}<article>
        <header><h4>{group.title}</h4><button class="btn sm" type="button" onclick={() => excluded = [...excluded, index]}>Exclude from this view</button></header>
        <p>{group.summary}</p>
        {#if group.measurements.length}
          <dl>{#each group.measurements as measurement, i (i)}<div><dt>{measurement.name}</dt><dd>{measurement.value ?? "Unknown"} {measurement.unit ?? ""}</dd></div>{/each}</dl>
          {#each [...new Set(group.measurements.map((item) => item.unit ?? ""))] as unit (unit)}
            <ChartView kind="bar" title={`Recorded measurements ${unit}`} points={group.measurements.flatMap((item, row) => item.value !== null && (item.unit ?? "") === unit ? [{ label: item.name, series: unit || "value", value: item.value, row }] : [])} />
          {/each}
        {/if}
        <details><summary>{group.evidence.length} supporting messages</summary>{#each group.evidence as item, i (i)}<blockquote><p>{item.quote}</p><a href={chatHref(item.chat_id, result.sources.find((source) => source.id === item.source_id)?.node ?? "", item.message_id)}>Open conversation</a></blockquote>{/each}</details>
        <details><summary>Continue this work in an agent</summary><CommandCopy text={continuation(index)} /></details>
        {#if kind === "repeated_instructions"}<InsightActions title={group.title} instruction={group.summary} evidence={group.evidence.map((item) => ({ ...item, node: result?.sources.find((source) => source.id === item.source_id)?.node ?? "" }))} />{/if}
      </article>{/if}
    {/each}
    {#if excluded.length}<button class="btn sm" type="button" onclick={() => excluded = []}>Restore excluded findings</button>{/if}
  {/if}
</section>

<Dialog.Root bind:open={consent}><Dialog.Content class="h-fit w-[min(520px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}><Dialog.Title>Send this analysis to your model?</Dialog.Title>
  <p>{kind === "sql" ? "The question and analytical schema will be sent to your configured model service to draft SQL." : "Up to 80 matching dialogue messages and 64,000 characters will be sent to your configured model service. Each message is capped at 4,000 characters."}</p>
  <p>History · {filters.since || "earliest"} through {filters.until || "latest"}{filters.project ? ` · ${filters.project}` : ""}{filters.agent ? ` · ${filters.agent}` : ""}{filters.machine ? ` · ${filters.machine}` : ""}</p>
  <p>This uses your configured API key. The service may charge for the request. You can review the model and key in Assistant settings.</p>
  {#if assistant.isError}<p>The model settings could not be checked. The analysis request will report any configuration error.</p>{/if}
  <div class="actions"><button class="btn" type="button" onclick={() => consent = false}>Cancel</button><button class="btn p" type="button" onclick={() => void analyze()}>Send and analyze</button></div>
</Dialog.Content></Dialog.Root>

<style>
  .interpret { display: grid; gap: 12px; padding: 20px; background: var(--surface-rail); border: var(--border-outline); border-radius: var(--radius-box); }
  h3, h4 { margin: 0; font-size: 15px; color: var(--text-strong); }
  p, summary, a { font-size: 12px; line-height: 1.65; color: var(--text-muted); margin: 0; }
  textarea { min-width: 0; width: 100%; padding: 12px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); font: inherit; resize: vertical; }
  .actions, header { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  header { justify-content: space-between; }
  article { padding-top: 20px; display: grid; gap: 12px; border-top: var(--border-divider); }
  blockquote { margin: 12px 0; padding-left: 12px; border-left: 2px solid var(--accent); }
  blockquote p { white-space: pre-wrap; }
  summary { cursor: pointer; }
  :global(.insightinterpret-code) { font: 12px/1.6 var(--type-mono); overflow: auto; }
  dl { display: flex; flex-wrap: wrap; gap: 20px; font-size: 12px; } dd { margin: 4px 0 0; color: var(--text-strong); }
</style>
