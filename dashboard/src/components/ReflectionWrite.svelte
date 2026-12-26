<script lang="ts">
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import SparkleIcon from "phosphor-svelte/lib/SparkleIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import type { Reflection } from "../lib/api";
import type { Period } from "../lib/reflectionPeriod";
import { settingsHref } from "../lib/route.svelte";

// How the written part of a month stands. Bondito writes a month by itself
// when it is opened with nothing written, so here it is shown writing,
// failing with a way to try again, or offered again for a month whose
// history changed; without Bondito, where to set it up. `stale` says the
// earlier writeup no longer matches.
let {
  period,
  mashy,
  stale = false,
  chats,
  writing = null,
  refused = "",
  onwrite,
}: {
  period: Period;
  /** Whether Bondito is set up and on. */
  mashy: boolean;
  stale?: boolean;
  /** The month's chats: with none, there is nothing to write. */
  chats: number;
  writing?: Reflection["writing"];
  /** Why the server would not start writing, when it would not. */
  refused?: string;
  onwrite: () => void;
} = $props();
const failure = $derived(refused || (writing?.state === "failed" ? writing.reason : ""));
// About to start: an unwritten month Bondito writes by itself.
const busy = $derived(
  !failure && (writing?.state === "writing" || (!stale && mashy && chats > 0 && writing === null)),
);
</script>

<section class="card write" class:stale={stale && !busy} aria-labelledby="reflection-write" aria-busy={busy}>
  {#if busy}
    <h2 id="reflection-write" role="status"><span class="spark"><Icon icon={SparkleIcon} size={16} /></span>Bondito is writing your month…</h2>
    <p>It reads the chats of {period.short} and cites a message for every claim. This takes a minute or two; the numbers below are already counted.</p>
  {:else if failure}
    <h2 id="reflection-write"><Icon icon={WarningIcon} size={16} state="strong" />Bondito could not write {period.short}</h2>
    <p role="alert">{failure}</p>
    {#if mashy}<div class="actions"><button class="btn" type="button" onclick={onwrite}><Icon icon={ArrowClockwiseIcon} size={15} />Try again</button></div>{/if}
  {:else}
    {#if stale}
      <h2 id="reflection-write"><Icon icon={WarningIcon} size={16} state="strong" />History changed since this was written</h2>
      <p>Chats were added or changed after it was written, so its words may no longer match. The numbers below are current.</p>
    {:else if chats === 0}
      <h2 id="reflection-write">No chats in {period.short}</h2>
      <p>There is nothing to write about yet.</p>
    {:else}
      <h2 id="reflection-write">{period.short} is not written yet</h2>
    {/if}
    {#if !mashy && chats > 0}
      <p>Bondito writes your month once its model service is set up. <a class="a" href={settingsHref("assistant")}>Set up Bondito</a></p>
    {:else if stale && chats > 0}
      <div class="actions"><button class="btn p" type="button" onclick={onwrite}><Icon icon={SparkleIcon} size={15} state="strong" />Write again</button></div>
    {/if}
  {/if}
</section>

<style>
  .write { display: grid; gap: 12px; }
  .write.stale { border-color: var(--status-needs-you); }
  h2 { display: flex; align-items: center; gap: 8px; margin: 0; font-size: 17px; color: var(--text-strong); letter-spacing: -0.02em; }
  .stale h2 { color: var(--text-strong); }
  p { margin: 0; color: var(--text-muted); font-size: 13.5px; line-height: 1.6; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .spark { display: inline-flex; color: var(--text-muted); animation: breathe 2.4s ease-in-out infinite; }
  @keyframes breathe { 50% { opacity: 0.35; } }
  @media (prefers-reduced-motion: reduce) { .spark { animation: none; } }
  @media (max-width: 600px) { .actions > * { flex: 1 1 100%; justify-content: center; } }
</style>
