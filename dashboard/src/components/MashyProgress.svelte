<script lang="ts">
import type { QuestionProgress as Progress } from "../lib/questionProgress";
import { WAITING_INTERVAL, waitingPhrase } from "../lib/waiting";
import QuestionProgress from "./QuestionProgress.svelte";

let { progress }: { progress: Progress | null } = $props();
let waited = $state(0);
$effect(() => {
  if (progress) return;
  waited = 0;
  const timer = setInterval(() => {
    waited += 1;
  }, WAITING_INTERVAL);
  return () => clearInterval(timer);
});
</script>

{#if progress}
  <QuestionProgress {progress} />
{:else}
  <p class="mashy-wait">
    <span class="sr-only" role="status">Searching your history…</span>
    <span class="mashy-ring" aria-hidden="true"></span>
    {#key waited}<span class="mashy-phrase" aria-hidden="true">{waitingPhrase(waited)}</span>{/key}
  </p>
{/if}
