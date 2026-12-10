<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import DownloadSimpleIcon from "phosphor-svelte/lib/DownloadSimpleIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { promptLinks } from "../lib/agentPrompt";
import type { ActionSheet } from "../lib/reflectionActions";

// One fix's action as a sheet: its text to read or edit, and the prompt that
// hands it to an agent. Nothing is saved from here; the agent asks first.
let { sheet, open = $bindable(false) }: { sheet: ActionSheet | null; open?: boolean } = $props();
let draft = $state("");
let notice = $state("");
$effect(() => {
  draft = sheet?.text ?? "";
  notice = "";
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
  header { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  p { margin: 0; color: var(--text-muted); font-size: 13.5px; line-height: 1.6; }
  .lede { font-size: 12.5px; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 4px; }
  textarea { width: 100%; margin: 10px 0; padding: 12px; background: var(--surface-field); color: var(--text-body); border: var(--border-strong); border-radius: var(--radius-field); resize: vertical; font: 12px/1.6 var(--type-mono); }
</style>
