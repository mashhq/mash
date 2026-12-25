<script lang="ts">
import { useQueryClient } from "@tanstack/svelte-query";
import { onDestroy, untrack } from "svelte";
import type { QuestionProgress as Progress } from "../lib/questionProgress";
import {
  type QuestionAnswer as Answer,
  answerQuestion,
  type QuestionSection,
  type ReportPage,
  saveQuestion,
} from "../lib/reportDocuments";
import QuestionAnswer from "./QuestionAnswer.svelte";
import QuestionProgress from "./QuestionProgress.svelte";

// The saved section holds the question and period. Each press reads current
// evidence in one model conversation; the answer is held only in this session.
let { page, section, mashy }: { page: ReportPage; section: QuestionSection; mashy: boolean } =
  $props();
const client = useQueryClient();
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
let saving = $state(false);
let savedWording = $state("");
let progress = $state<Progress | null>(null);
let controller: AbortController | undefined;
onDestroy(() => controller?.abort());

async function save(): Promise<void> {
  saving = true;
  refused = "";
  const wording = section.question;
  try {
    await saveQuestion(wording);
    savedWording = wording;
    await client.invalidateQueries({ queryKey: ["insights", "saved-questions"] });
  } catch (error) {
    refused = error instanceof Error ? error.message : "The question could not be saved.";
  } finally {
    saving = false;
  }
}

async function ask(): Promise<void> {
  if (working) return;
  working = true;
  refused = "";
  const request = new AbortController();
  controller = request;
  progress = { phase: "answering", lookups: 0 };
  const answerKey = key;
  try {
    const found = await answerQuestion(page, section.id, {
      signal: request.signal,
      progress: (value) => {
        progress = value;
      },
    });
    answer = found.answer;
    client.setQueryData(answerKey, found.answer);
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
</script>

<section class="question" aria-label={section.question}>
  <h2>{section.question}</h2>
  <p class="muted">{section.period === "all_history" ? "All history · Report filters apply" : "Report period"}</p>
  {#if progress}
    <QuestionProgress {progress} />
  {:else if answer}
    <QuestionAnswer {answer} />
  {:else}
    <p class="muted">Answer sends your question and retrieved evidence to your configured model service. Each press reads current history within these filters. Answers are not saved.</p>
  {/if}
  {#if refused}<p role="alert" class="muted">{refused}</p>{/if}
  <div class="controls">
    {#if working}<button type="button" class="btn" onclick={() => controller?.abort()}>Stop</button>{/if}
    <button type="button" class="btn" disabled={!mashy || working} onclick={() => void ask()}>{answer ? "Answer again" : "Answer"}</button>
    <button type="button" class="btn" disabled={saving || savedWording === section.question} onclick={() => void save()}>{savedWording === section.question ? "Question saved" : saving ? "Saving…" : "Save question"}</button>
    {#if !mashy}<p class="muted"><a href="#/settings?section=assistant">Set up Bondito</a> to answer your own questions.</p>{/if}
  </div>
</section>

<style>
  .question { display: grid; gap: 10px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 15px; line-height: 1.4; overflow-wrap: anywhere; }
  .muted { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .controls { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
</style>
