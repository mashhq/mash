<script lang="ts">
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import Icon from "$lib/components/Icon.svelte";
import { promptLinks } from "../lib/agentPrompt";
import { sectionIcons } from "../lib/reflectionTints";
import TopicTile from "./TopicTile.svelte";

// "A moment to reflect": questions to think through with an agent. Each
// opens a new chat with its prompt typed in; nothing is sent by itself.
let {
  questions,
  opened,
}: {
  questions: readonly {
    readonly text: string;
    readonly prompt: string;
    readonly icon?: string | null | undefined;
  }[];
  /** A question open at first, by position; for stories. */
  opened?: number | undefined;
} = $props();
let open = $state<number | undefined>();
let notice = $state("");
$effect(() => {
  open = opened;
});
async function copy(prompt: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(prompt);
    notice = "Prompt copied.";
  } catch {
    notice = "Copy failed. Select the prompt and copy it yourself.";
  }
}
</script>

<section class="card qs" aria-labelledby="reflection-questions">
  <h2 class="eyebrow" id="reflection-questions">A moment to reflect</h2>
  {#each questions as question, index (index)}
    <div class="q" class:on={open === index}>
      <button type="button" aria-expanded={open === index} onclick={() => { open = open === index ? undefined : index; notice = ""; }}><TopicTile icon={question.icon} fallback={sectionIcons.question} /><span class="txt">{question.text}<small>{open === index ? "Think it through with your agent" : "Open to think it through with your agent"}</small></span></button>
      {#if open === index}
        <p class="prompt">{question.prompt}</p>
        <div class="actions">
          {#each promptLinks(question.prompt) as link (link.agent)}<a class="btn sm" href={link.url}><Icon icon={ArrowSquareOutIcon} size={14} />Open in {link.app}</a>{/each}
          <button class="btn sm" type="button" onclick={() => void copy(question.prompt)}><Icon icon={CopyIcon} size={14} />Copy prompt</button>
        </div>
        {#if notice}<p class="notice" role="status">{notice}</p>{/if}
      {/if}
    </div>
  {/each}
</section>

<style>
  .qs { display: grid; gap: 8px; }
  h2 { margin: 0 0 2px; }
  .q { display: grid; gap: 10px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); }
  .q.on { padding-bottom: 12px; }
  button:not(.btn) { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: start; gap: 12px; width: 100%; padding: 12px 14px; border: 0; background: none; color: var(--text-strong); font-weight: var(--weight-label); line-height: 1.45; text-align: left; cursor: pointer; }
  button:not(.btn):hover { background: var(--surface-hover); }
  .txt { display: grid; gap: 4px; }
  small { color: var(--text-faint); font-size: 12px; font-weight: var(--weight-regular); }
  .prompt { margin: 0 14px; padding: 10px 12px; border-radius: var(--radius-5); background: var(--surface-well); color: var(--text-muted); font-size: 12.5px; line-height: 1.55; }
  .actions { display: flex; flex-wrap: wrap; gap: 6px; margin: 0 14px; }
  .notice { margin: 0 14px; font-size: 12px; color: var(--text-muted); }
</style>
