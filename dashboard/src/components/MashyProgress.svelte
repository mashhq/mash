<script lang="ts">
import { WAITING_INTERVAL, waitingPhrase } from "../lib/waiting";

let waited = $state(0);
$effect(() => {
  waited = 0;
  const timer = setInterval(() => {
    waited += 1;
  }, WAITING_INTERVAL);
  return () => clearInterval(timer);
});
</script>

  <p class="mashy-wait">
    <span class="sr-only" role="status">Searching your history…</span>
    <span class="mashy-ring" aria-hidden="true"></span>
    {#key waited}<span class="mashy-phrase" aria-hidden="true">{waitingPhrase(waited)}</span>{/key}
  </p>
