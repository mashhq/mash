<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import { onDestroy, untrack } from "svelte";
import type { QuestionProgress as Progress } from "../lib/questionProgress";
import {
  type QuestionAnswer as Answer,
  answerQuestion,
  answerWasWrong,
  type QuestionSection,
  type ReportPage,
  saveQuestion,
} from "../lib/reportDocuments";
import QuestionAnswer from "./QuestionAnswer.svelte";
import QuestionProgress from "./QuestionProgress.svelte";

// A report's own-question section. Answers are never kept: pressing
// Answer runs the section's method (written and kept in the report the
// first time) within the report's scope and period. A model reads chats
// only after the person approves a budget; another reading is a re-ask
// that leaves the report as it is.
let { page, section, mashy }: { page: ReportPage; section: QuestionSection; mashy: boolean } =
  $props();
const client = useQueryClient();
// The last answer is held for this session only, so it outlives the report
// being read again when its plan is kept; it is never stored.
const key = $derived([
  "insights",
  "report-question",
  page.prepared.report.id,
  page.prepared.scope_key,
  section.id,
  section.question,
  section.period ?? "report",
]);
let answer = $state<Answer | null>(untrack(() => client.getQueryData<Answer>(key) ?? null));
let working = $state(false);
let refused = $state("");
let saved = $state(false);
let noted = $state(false);
let progress = $state<Progress | null>(null);
let controller: AbortController | undefined;
onDestroy(() => controller?.abort());

async function ask(options: { approved?: string; alternative?: number } = {}): Promise<void> {
  if (working) return;
  working = true;
  refused = "";
  const request = new AbortController();
  controller = request;
  progress = { phase: "planning", interpretation: "", steps: [], parts: [] };
  const answerKey = key;
  try {
    const found = await answerQuestion(page, section.id, {
      ...options,
      signal: request.signal,
      progress: (value) => {
        progress = value;
      },
    });
    answer = found.answer;
    client.setQueryData(answerKey, found.answer);
    saved = false;
    noted = false;
    // The plan was kept in the report: read its new revision.
    if (found.revision !== page.prepared.report.revision)
      await client.invalidateQueries({ queryKey: ["insights", "report-documents"] });
  } catch (error) {
    refused = request.signal.aborted
      ? "Stopped."
      : error instanceof Error
        ? error.message
        : "The question could not be answered.";
  } finally {
    progress = null;
    controller = undefined;
    working = false;
  }
}

async function keep(): Promise<void> {
  if (!answer) return;
  try {
    await saveQuestion(section.question, answer.plan);
    saved = true;
  } catch (error) {
    refused = error instanceof Error ? error.message : "The question could not be saved.";
  }
}

async function wrong(): Promise<void> {
  if (!answer) return;
  try {
    await answerWasWrong(section.question, answer.plan, null);
    noted = true;
  } catch (error) {
    refused = error instanceof Error ? error.message : "That could not be noted.";
  }
}
</script>

<section class="question" aria-label={section.question}>
  <h2>{section.question}</h2>
  <p class="muted">{section.period === "all_history" ? "All history · Report filters apply" : "Report period"}</p>
  {#if progress}
    <QuestionProgress {progress} />
  {:else if answer}
    <QuestionAnswer
      {answer}
      busy={working}
      {saved}
      onapprove={(approved) => void ask({ approved })}
      onalternative={section.plan ? (alternative) => void ask({ alternative }) : undefined}
      onsave={() => void keep()}
      onwrong={noted ? undefined : () => void wrong()}
    />
    {#if noted}<p class="muted">Noted as wrong; it is kept for testing how Mash answers.</p>{/if}
  {:else}
    <p class="muted">Answers come from stored notes and counts first; a model reads chats only after you approve a budget. Answers are not kept: each press reads history as it is.</p>
  {/if}
  {#if refused}<p role="alert" class="muted">{refused}</p>{/if}
  <div class="controls">
    {#if working}<button type="button" class="btn" onclick={() => controller?.abort()}>Stop</button>{/if}
    <button type="button" class="btn" disabled={!mashy || working} onclick={() => void ask()}>{answer ? "Answer again" : "Answer"}</button>
    {#if !mashy}<p class="muted"><a href="#/settings?section=assistant">Set up Mashy</a> to answer your own questions.</p>{/if}
  </div>
</section>

<style>
  .question { display: grid; gap: 10px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 15px; line-height: 1.4; overflow-wrap: anywhere; }
  .muted { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .controls { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
</style>
