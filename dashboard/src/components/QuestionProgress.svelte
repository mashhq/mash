<script lang="ts">
import type { QuestionProgress } from "../lib/questionProgress";

let { progress }: { progress: QuestionProgress } = $props();
</script>

<div class="grid min-w-0 gap-1 text-xs text-[var(--text-muted)]" aria-label="Answer progress">
  <p role="status">{progress.phase === "looking" ? "Reading the evidence…" : "Answering your question…"}</p>
  {#if progress.lookups > 0}<p>{progress.lookups} lookups requested</p>{/if}
</div>
