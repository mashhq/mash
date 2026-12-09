<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import DownloadSimpleIcon from "phosphor-svelte/lib/DownloadSimpleIcon";
import LightbulbIcon from "phosphor-svelte/lib/LightbulbIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { promptLinks } from "../lib/agentPrompt";
import type { Observation, ReflectionContext, SuggestionAction } from "../lib/reflection";
import { type ActionSheet, actionLabel, actionSheet } from "../lib/reflectionActions";
import ReflectionEvidence from "./ReflectionEvidence.svelte";

// "One thing to try": a suggestion with its evidence and what can be done
// about it. Each action opens a sheet with the text; the dashboard writes
// nothing, and the agent it hands over to asks before it saves or edits.
let {
  suggestion,
  context,
  showEvidence = false,
  sheetIndex,
}: {
  suggestion: Observation & { readonly actions: readonly SuggestionAction[] };
  context: ReflectionContext;
  showEvidence?: boolean;
  /** An action whose sheet is open at first; for stories. */
  sheetIndex?: number | undefined;
} = $props();
let evidenceOpen = $state(false);
let sheet = $state<ActionSheet | null>(null);
let draft = $state("");
let notice = $state("");
let open = $state(false);
$effect(() => {
  evidenceOpen = showEvidence;
});
function show(action: SuggestionAction): void {
  sheet = actionSheet(action, context, suggestion.evidence);
  draft = sheet.text;
  notice = "";
  open = true;
}
$effect(() => {
  const action = sheetIndex === undefined ? undefined : suggestion.actions[sheetIndex];
  if (action) show(action);
});
async function copy(text: string, what: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    notice = `${what} copied.`;
  } catch {
    notice = "Copy failed. Select the text and copy it yourself.";
  }
}
function download(name: string): void {
  const url = URL.createObjectURL(new Blob([draft], { type: "text/markdown;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  notice = "Download started.";
}
const handoff = $derived(
  sheet ? (sheet.download ? sheet.prompt.replace(sheet.text, draft) : sheet.prompt) : "",
);
</script>

<section class="card try" aria-labelledby="reflection-try">
  <h2 class="eyebrow" id="reflection-try"><Icon icon={LightbulbIcon} size={14} />One thing to try</h2>
  <p class="lead">{suggestion.title}</p>
  <p>{suggestion.detail}</p>
  {#if suggestion.evidence.length}
    <button class="toggle" type="button" aria-expanded={evidenceOpen} onclick={() => (evidenceOpen = !evidenceOpen)}>{evidenceOpen ? "Hide" : "See"} the {suggestion.evidence.length === 1 ? "message" : `${suggestion.evidence.length} messages`}</button>
    {#if evidenceOpen}<ReflectionEvidence evidence={suggestion.evidence} {context} />{/if}
  {/if}
  {#if suggestion.actions.length}
    <div class="actions">{#each suggestion.actions as action, index (index)}<button class="btn" class:p={index === 0} type="button" onclick={() => show(action)}>{actionLabel(action)}</button>{/each}</div>
  {/if}
</section>

<Dialog.Root bind:open><Dialog.Content class="h-fit w-[min(680px,96vw)] max-h-[92vh] overflow-auto p-5" aria-describedby={undefined}>
  {#if sheet}
    <header><Dialog.Title>{sheet.title}</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
    <p class="lede">{sheet.lede}</p>
    <label for="reflection-action-text" class="sr-only">{sheet.title}</label>
    <textarea id="reflection-action-text" bind:value={draft} rows={Math.min(14, draft.split("\n").length + 1)} spellcheck="false" readonly={!sheet.download}></textarea>
    <div class="actions">
      {#each promptLinks(handoff) as link (link.agent)}<a class="btn" class:p={link.agent === "claude-code"} href={link.url}><Icon icon={ArrowSquareOutIcon} size={15} state={link.agent === "claude-code" ? "strong" : "rest"} />Hand to {link.app}</a>{/each}
      <button class="btn" type="button" onclick={() => void copy(handoff, "Prompt")}><Icon icon={CopyIcon} size={15} />Copy prompt</button>
      {#if sheet.download}<button class="btn" type="button" onclick={() => download(sheet?.download ?? "SKILL.md")}><Icon icon={DownloadSimpleIcon} size={15} />Download {sheet.download}</button>{/if}
    </div>
    <p class="lede">Nothing is saved from here. Your agent shows what it will save or change and waits for you.</p>
    {#if notice}<p role="status">{notice}</p>{/if}
  {/if}
</Dialog.Content></Dialog.Root>

<style>
  .try { display: grid; gap: 10px; border-color: var(--linked-line); }
  h2 { margin: 0; }
  .lead { margin: 0; color: var(--text-strong); font-size: 17px; font-weight: var(--weight-strong); line-height: 1.4; letter-spacing: -0.015em; }
  p { margin: 0; color: var(--text-muted); font-size: 13.5px; line-height: 1.6; }
  .toggle { justify-self: start; padding: 2px 0; border: 0; background: none; color: var(--text-body); font-weight: var(--weight-label); text-decoration: underline; text-decoration-color: var(--link-line); cursor: pointer; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 4px; }
  header { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  .lede { font-size: 12.5px; }
  textarea { width: 100%; margin: 10px 0; padding: 12px; background: var(--surface-field); color: var(--text-body); border: var(--border-strong); border-radius: var(--radius-field); resize: vertical; font: 12px/1.6 var(--type-mono); }
</style>
