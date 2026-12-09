<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import SparkleIcon from "phosphor-svelte/lib/SparkleIcon";
import WarningIcon from "phosphor-svelte/lib/WarningIcon";
import Icon from "$lib/components/Icon.svelte";
import { promptLinks } from "../lib/agentPrompt";
import { type Period, reflectCommand } from "../lib/reflectionPeriod";
import CommandCopy from "./CommandCopy.svelte";

// Asking for the written part of a reflection: Mashy writes it here when the
// dashboard has a model configured, or the reader's own agent writes it with
// the plugin's command. `stale` says the earlier one no longer matches.
let {
  period,
  mashy,
  stale = false,
  generating = false,
  failure = "",
  ongenerate,
}: {
  period: Period;
  /** Whether Mashy is configured to write here. */
  mashy: boolean;
  stale?: boolean;
  generating?: boolean;
  failure?: string;
  ongenerate: () => void;
} = $props();
const command = $derived(reflectCommand(period));
</script>

<section class="card write" class:stale aria-labelledby="reflection-write">
  {#if stale}
    <h2 id="reflection-write"><Icon icon={WarningIcon} size={16} state="strong" />History changed since this was written</h2>
    <p>Chats were added or forgotten after it was written, so its words may no longer match. The numbers below are current.</p>
  {:else}
    <h2 id="reflection-write">{period.short} is not written yet</h2>
    <p>The numbers below are counted by Mash. The words, what you worked on and what to try next are written from your chats, by Mashy or by your own agent, with every claim citing its messages.</p>
  {/if}
  <div class="actions">
    {#if mashy}<button class="btn p" type="button" disabled={generating} onclick={ongenerate}><Icon icon={SparkleIcon} size={15} state="strong" />{generating ? "Mashy is writing…" : stale ? "Write again with Mashy" : "Generate with Mashy"}</button>{/if}
    {#each promptLinks(command) as link (link.agent)}<a class="btn" href={link.url}><Icon icon={ArrowSquareOutIcon} size={15} />Write with {link.app}</a>{/each}
  </div>
  {#if failure}<p class="fail" role="alert">{failure}</p>{/if}
  <p class="hint">Or run this in Claude Code or Codex with the Mash plugin:</p>
  <CommandCopy text={command} />
</section>

<style>
  .write { display: grid; gap: 12px; }
  .write.stale { border-color: var(--status-warn-text); }
  h2 { display: flex; align-items: center; gap: 8px; margin: 0; font-size: 17px; color: var(--text-strong); letter-spacing: -0.02em; }
  .stale h2 { color: var(--status-warn-text); }
  p { margin: 0; color: var(--text-muted); font-size: 13.5px; line-height: 1.6; }
  .hint { font-size: 12.5px; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  @media (max-width: 600px) { .actions > * { flex: 1 1 100%; justify-content: center; } }
</style>
