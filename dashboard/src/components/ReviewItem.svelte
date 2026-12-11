<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import Icon from "$lib/components/Icon.svelte";
import { currentOf } from "../lib/memoryView";
import { label, scopeLabel, scopeName } from "../lib/records";
import { type QueueItem, reviewPrompt, wording } from "../lib/reviewQueue";
import { chatHref, recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint } from "../lib/topicIcons";
import ChatPlace from "./ChatPlace.svelte";
import TopicTile from "./TopicTile.svelte";

// One thing in the "Needs you" queue: a memory, or the two memories of a
// conflict side by side, each with the words it rests on. The one action
// copies a prompt for the reader's agent; nothing here changes a memory.
let {
  item,
  localNode = "",
  back = "#/records",
}: {
  item: QueueItem;
  /** This machine; a memory saved on another is changed there. */
  localNode?: string;
  back?: string;
} = $props();
const prompt = $derived(reviewPrompt(item, localNode));
const words = $derived(wording[item.reason]);
const elsewhere = $derived([
  ...new Set(
    item.records
      .map(({ record }) => record.node)
      .filter((node) => node && localNode && node !== localNode),
  ),
]);
let copied = $state<"" | "yes" | "no">("");
async function copy(): Promise<void> {
  try {
    await navigator.clipboard.writeText(prompt);
    copied = "yes";
  } catch {
    copied = "no";
  }
}
function day(ms: number): string {
  return new Date(ms).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}
</script>

<article class="ri" class:pair={item.records.length > 1} aria-label={words.title}>
  <div class="ri-r">
    {#each item.records as entry (JSON.stringify([entry.record.node, entry.record.id]))}
      {@const revision = currentOf(entry.record)}
      {#if revision}
        {@const source = revision.evidence[0]}
        <section class="ri-m">
          <h3><TopicTile icon={entry.record.icon} fallback={kindFallback[revision.details.kind] ?? "pencil-simple"} tint={kindTint(revision.details.kind)} compact /><a href={recordHref(entry.record.id, entry.record.node, back)}>{revision.statement}</a></h3>
          <p class="ri-f">
            <span class="ink-{revision.details.kind}">{label(revision.details.kind)}</span>
            <span class="sep" aria-hidden="true">·</span>
            <span title={scopeLabel(entry.record.scope)}>{scopeName(entry.record.scope)}</span>
            <span class="sep" aria-hidden="true">·</span>
            <ChatPlace agent={entry.agent ?? undefined} machine={entry.record.node} />
            <span class="sep" aria-hidden="true">·</span>
            <span>Saved {day(revision.recordedAt)}</span>
            {#if entry.validFrom !== null}<span class="sep" aria-hidden="true">·</span><span>Holds since {day(entry.validFrom)}</span>{/if}
          </p>
          {#if source}
            <blockquote class:gone={item.reason === "source_changed"}>“{source.quote}”</blockquote>
            <a class="ri-go" href={chatHref(source.chatId, entry.record.node, source.messageId)}>Open the message<Icon icon={CaretRightIcon} size={14} /></a>
          {/if}
        </section>
      {/if}
    {/each}
  </div>
  <div class="ri-a">
    <button class="btn sm" type="button" onclick={() => void copy()}><Icon icon={copied === "yes" ? CheckIcon : CopyIcon} size={14} />{words.action}</button>
    <span class="ri-n" role="status">
      {#if copied === "yes"}Copied. Paste it into your agent{#if elsewhere.length}{" "}on {elsewhere.join(" and ")}{/if}.
      {:else if copied === "no"}Copy this into your agent: <code>{prompt}</code>
      {:else if elsewhere.length}Saved on {elsewhere.join(" and ")}: run it there.{/if}
    </span>
  </div>
</article>

<style>
  .ri {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 16px 18px;
    border: var(--border-outline);
    border-radius: var(--radius-7);
    background: var(--surface-raised);
    container-type: inline-size;
  }
  .ri-r {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 12px;
  }
  .pair .ri-r {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .ri-m {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .pair .ri-m {
    padding: 14px 16px;
    border: var(--border-outline);
    border-radius: var(--radius-6);
    background: var(--surface-muted);
  }
  h3 {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    font-size: 15px;
    font-weight: var(--weight-strong);
    line-height: 1.4;
    color: var(--text-strong);
    overflow-wrap: anywhere;
  }
  /* Beside the tile the statement sits on its optical centre. */
  h3 a {
    min-width: 0;
    padding-top: 6px;
  }
  h3 a:hover {
    color: var(--accent);
  }
  .ri-f {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 7px;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .sep {
    color: var(--text-faint);
  }
  blockquote {
    margin: 0;
    padding: 8px 12px;
    border-left: 2px solid var(--linked-line);
    border-radius: var(--radius-3);
    background: var(--surface-muted);
    font-size: 14px;
    line-height: 1.5;
    color: var(--text-body);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .pair blockquote {
    background: none;
  }
  blockquote.gone {
    border-left-color: var(--status-bad);
  }
  .ri-go {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    align-self: flex-start;
    font-size: 13px;
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  .ri-go:hover {
    color: var(--accent);
  }
  .ri-a {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .ri-n {
    min-width: 0;
    font-size: 12.5px;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }
  .ri-n code {
    font-family: var(--type-mono);
    color: var(--text-strong);
    user-select: all;
  }
  @container (max-width: 560px) {
    .pair .ri-r {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
