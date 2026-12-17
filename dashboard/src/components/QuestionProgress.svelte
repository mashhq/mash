<script lang="ts">
import type { QuestionProgress } from "../lib/questionProgress";
import { chatHref } from "../lib/route.svelte";

let { progress }: { progress: QuestionProgress } = $props();
const phases = {
  planning: "Planning the answer…",
  running: "Reading the evidence…",
  writing: "Writing the answer…",
  finished: "Evidence ready; finishing the answer…",
  failed: "The evidence lookup failed.",
};
const results = {
  done: "done",
  failed: "failed",
  waiting: "needs approval",
  yours: "ready for you",
  skipped: "not run",
};
</script>

<div class="grid min-w-0 gap-2">
  <header class="grid gap-1 text-xs text-[var(--text-muted)]" aria-label="Answer progress">
    <p role="status">{phases[progress.phase]}</p>
    {#if progress.interpretation}<p>Read as: {progress.interpretation}</p>{/if}
    <ol class="grid gap-1" aria-label="Question steps">
      {#each progress.steps as step (step.id)}
        <li>{step.method.replaceAll("_", " ")} · {step.state.state === "finished" ? results[step.state.result] : step.state.state}</li>
      {/each}
    </ol>
  </header>
  {#if progress.parts.length}
    <p class="text-xs text-[var(--text-muted)]">Answer in progress</p>
    {#each progress.parts as part, index (index)}
      <p class="text-sm leading-relaxed wrap-anywhere text-[var(--text-body)]">{part.text}{#each part.citations as citation, at (at)}{#if citation.chat_id}<a class="ml-1 align-super text-xs text-[var(--text-muted)]" href={chatHref(citation.chat_id, citation.node ?? "", citation.message_id ?? "")} title={citation.quote ?? "Open the message"}>{at + 1}</a>{/if}{/each}</p>
    {/each}
  {/if}
</div>
