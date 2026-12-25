<script lang="ts">
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { type InstructionEvidence, memoryHandoff, skillDraft } from "../lib/insightActions";

let {
  title,
  instruction,
  evidence,
}: { title: string; instruction: string; evidence: readonly InstructionEvidence[] } = $props();
let mode = $state<"memory" | "skill">("skill");
let open = $state(false);
let draft = $state("");
let notice = $state("");
function prepare(next: "memory" | "skill"): void {
  mode = next;
  draft =
    next === "skill"
      ? skillDraft(title, instruction, evidence)
      : memoryHandoff(instruction, evidence);
  notice = "";
  open = true;
}
async function copy(): Promise<void> {
  try {
    await navigator.clipboard.writeText(draft);
    notice = "Copied.";
  } catch {
    notice = "Select the text above and copy it manually.";
  }
}
function download(): void {
  const url = URL.createObjectURL(new Blob([draft], { type: "text/markdown;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = "SKILL.md";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  notice = "Download started.";
}
</script>

<div class="actions"><button class="btn sm" type="button" disabled={!evidence.length} onclick={() => prepare("memory")}>Prepare memory handoff</button><button class="btn sm" type="button" disabled={!evidence.length} onclick={() => prepare("skill")}>Draft skill</button></div>
<Dialog.Root bind:open><Dialog.Content class="h-fit w-[min(760px,96vw)] max-h-[92vh] overflow-auto p-5" aria-describedby={undefined}>
  <header><Dialog.Title>{mode === "skill" ? "Draft a reusable skill" : "Prepare memory handoff"}</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close draft"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
  <p>{mode === "skill" ? "Edit the guidance and describe when it applies before adding it to your agent’s skills." : "Paste this into an agent with Ragabond’s save-memory skill. The agent can review the evidence and ask for your confirmation before saving."}</p>
  <label for="insight-action-draft">{mode === "skill" ? "SKILL.md draft" : "Memory handoff"}</label>
  <textarea id="insight-action-draft" bind:value={draft} rows="16" spellcheck="false"></textarea>
  <p>The draft includes selected conversation excerpts and their evidence IDs.</p>
  <div class="actions"><button class="btn" type="button" disabled={!draft.trim()} onclick={() => void copy()}>Copy {mode === "skill" ? "draft" : "handoff"}</button>{#if mode === "skill"}<button class="btn p" type="button" disabled={!draft.trim()} onclick={download}>Download SKILL.md</button>{/if}</div>
  {#if notice}<p role="status">{notice}</p>{/if}
</Dialog.Content></Dialog.Root>

<style>
  .actions, header { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  header { justify-content: space-between; }
  p, label { color: var(--text-muted); font-size: 12px; line-height: 1.6; }
  textarea { width: 100%; padding: 12px; background: var(--surface-field); color: var(--text-body); border: var(--border-strong); border-radius: var(--radius-field); resize: vertical; font: 12px/1.6 var(--type-mono); }
</style>
