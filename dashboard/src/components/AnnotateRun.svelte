<script lang="ts">
import { type Run, runLine } from "../lib/annotations";

// An annotation run as one quiet line: how far it got while it runs, with a
// thin bar and a way to stop it, and what it did once it ended. A run that
// stopped at the estimate the person approved offers a new estimate for the
// chats it did not reach.
let {
  run,
  cancelling = false,
  oncancel,
  oncontinue,
}: {
  run: Run;
  cancelling?: boolean;
  oncancel?: () => void;
  /** Estimate the chats a run stopped at its approved estimate did not reach. */
  oncontinue?: () => void;
} = $props();
const share = $derived(
  run.planned ? Math.min(1, (run.done + run.failed + run.excluded) / run.planned) : 0,
);
</script>

<div class="ar" role="status">
  <span class="ar-l">{runLine(run)}</span>
  {#if run.state === "running"}
    <span class="ar-b" aria-hidden="true"><span style:width="{share * 100}%"></span></span>
    {#if oncancel}<button class="btn sm" type="button" disabled={cancelling} onclick={oncancel}>{cancelling ? "Cancelling…" : "Cancel"}</button>{/if}
  {:else if run.over_estimate && oncontinue}
    <button class="btn sm" type="button" onclick={oncontinue}>Estimate the rest</button>
  {/if}
</div>

<style>
  .ar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    min-width: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 1.45;
  }
  .ar-l {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .ar-b {
    flex: 1 1 80px;
    height: 4px;
    min-width: 80px;
    border-radius: var(--radius-pill);
    background: var(--surface-muted);
    overflow: hidden;
  }
  .ar-b > span {
    display: block;
    height: 100%;
    background: var(--toggle-on);
    transition: width 200ms;
  }
</style>
