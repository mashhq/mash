<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import { stableRead } from "../lib/queries";
import {
  answerQuestion,
  type QuestionSection,
  questionAnswer,
  type ReportPage,
  type ReportQuestion,
} from "../lib/reportDocuments";
import QueryError from "./QueryError.svelte";
import QuestionAnswer from "./QuestionAnswer.svelte";

// A report's own-question section: the kept answer when there is one, and
// the press that answers it within the report's scope and period. Answering
// sends the question and what the steps find to the person's model; a model
// reads chats only after they approve its estimate.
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
]);
const kept = createQuery(() => ({
  ...stableRead,
  queryKey: key,
  queryFn: ({ signal }: { signal: AbortSignal }) => questionAnswer(page, section.id, signal),
}));
let working = $state(false);
let refused = $state("");

async function answer(approved: string | null = null): Promise<void> {
  if (working) return;
  working = true;
  refused = "";
  const asked = key;
  try {
    const found: ReportQuestion = await answerQuestion(page, section.id, approved);
    client.setQueryData(asked, found);
    // The plan was kept in the report: read its new revision.
    if (found.revision !== page.prepared.report.revision)
      await client.invalidateQueries({ queryKey: ["insights", "report-documents"] });
  } catch (error) {
    refused = error instanceof Error ? error.message : "The question could not be answered.";
  } finally {
    working = false;
  }
}
const held = $derived(kept.data?.answer ?? null);
</script>

<section class="question" aria-label={section.question}>
  <h2>{section.question}</h2>
  {#if held}
    <QuestionAnswer answer={held} stale={kept.data?.state === "stale"} approving={working} onapprove={(token) => void answer(token)} />
  {:else if kept.data?.state === "none"}
    <p class="muted">Not answered yet for this scope and period. Answering reads stored notes and counts first, and asks before a model reads any chat.</p>
  {/if}
  <QueryError title="Could not read this answer" query={kept} />
  {#if working}<p role="status" class="muted">Answering… This can take a minute; you can keep reading.</p>{/if}
  {#if refused}<p role="alert" class="muted">{refused}</p>{/if}
  <div class="controls">
    <button type="button" class="btn" disabled={!mashy || working || kept.isPending} onclick={() => void answer()}>{held ? "Answer again" : "Answer"}</button>
    {#if !mashy}<p class="muted"><a href="#/settings?section=assistant">Set up Mashy</a> to answer your own questions.</p>{/if}
  </div>
</section>

<style>
  .question { display: grid; gap: 10px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 15px; line-height: 1.4; overflow-wrap: anywhere; }
  .muted { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .controls { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
</style>
