<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { currentOf } from "../lib/memoryView";
import { label, type NativeRecord, scopeLabel, scopeName } from "../lib/records";
import {
  actionLabel,
  confirms,
  type Decide,
  type Decision,
  forgetPrompt,
  offered,
  pairOffers,
  ReviewRefused,
} from "../lib/review";
import { type QueueItem, type ReviewAction, reviewPrompt, wording } from "../lib/reviewQueue";
import { chatHref, recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint } from "../lib/topicIcons";
import ChatPlace from "./ChatPlace.svelte";
import TopicTile from "./TopicTile.svelte";

// One thing in the "Needs you" queue: a memory, or the two memories of a
// conflict side by side, each with the words it rests on. Where the
// dashboard takes reviews (`decide`), buttons record the reader's decision
// about the memory as shown; withdrawing one asks first. Forgetting, and
// anything that changes a memory's words, stays a prompt for the reader's
// agent, which is the one action where the dashboard takes no review.
let {
  item,
  localNode = "",
  back = "#/records",
  decide,
}: {
  item: QueueItem;
  /** This machine; a memory's words are changed where it was saved. */
  localNode?: string;
  back?: string;
  /** Saves a review; absent where this dashboard takes none. */
  decide?: Decide | undefined;
} = $props();
const prompt = $derived(reviewPrompt(item, localNode));
const words = $derived(wording[item.reason]);
const pair = $derived(item.records.length > 1);
const elsewhere = $derived([
  ...new Set(
    item.records
      .map(({ record }) => record.node)
      .filter((node) => node && localNode && node !== localNode),
  ),
]);
/** The single memory's review buttons; a pair's sit on its memories. */
const single = $derived(decide && !pair && item.records[0] ? offered(item.records[0]) : []);
const forgettable = $derived(
  decide && !pair && (item.reason === "unconfirmed" || item.reason === "source_changed"),
);
const reviewing = $derived(single.length > 0 || (decide && pairOffers(item.records, "holds")));

let copied = $state<"" | "review" | "forget" | "no">("");
let shown = $state("");
async function copy(text: string, what: "review" | "forget"): Promise<void> {
  shown = text;
  try {
    await navigator.clipboard.writeText(text);
    copied = what;
  } catch {
    copied = "no";
  }
}

let saving = $state(false);
let failure = $state("");
let asking = $state<Decision | null>(null);
// A click's operation, kept so that trying again after an unknown outcome
// repeats the same decision instead of making a second one.
const operations = new Map<string, string>();
async function save(decision: Decision): Promise<void> {
  if (!decide || saving) return;
  const key = [decision.action, decision.record.id, decision.record.currentRevision].join(" ");
  const operation = operations.get(key) ?? crypto.randomUUID();
  operations.set(key, operation);
  saving = true;
  failure = "";
  copied = "";
  try {
    await decide(decision, operation);
  } catch (error) {
    failure =
      error instanceof ReviewRefused && error.stale
        ? "Not changed: this list had changed. It is up to date now."
        : "Not changed. Try again.";
  } finally {
    saving = false;
  }
}
function choose(action: ReviewAction, record: NativeRecord, other?: NativeRecord): void {
  const decision = { action, record, ...(other ? { other } : {}) };
  if (confirms(action)) asking = decision;
  else void save(decision);
}
function confirmed(): void {
  const decision = asking;
  asking = null;
  if (decision) void save(decision);
}
const statementOf = (record: NativeRecord | undefined): string =>
  (record && currentOf(record)?.statement) ?? "";
function day(ms: number): string {
  return new Date(ms).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}
</script>

<article class="ri" class:pair aria-label={words.title} aria-busy={saving}>
  <div class="ri-r">
    {#each item.records as entry, index (JSON.stringify([entry.record.node, entry.record.id]))}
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
          {#if decide && pairOffers(item.records, "holds")}
            <button class="btn sm p ri-h" type="button" disabled={saving} onclick={() => choose("holds", entry.record, item.records[1 - index]?.record)}>{actionLabel.holds}</button>
          {/if}
        </section>
      {/if}
    {/each}
  </div>
  <div class="ri-a">
    {#each single as action, index (action)}
      <button class="btn sm" class:p={index === 0 && action !== "withdraw"} type="button" disabled={saving} onclick={() => item.records[0] && choose(action, item.records[0].record)}>{actionLabel[action]}</button>
    {/each}
    {#if decide && pairOffers(item.records, "both_hold")}
      <button class="btn sm" type="button" disabled={saving} onclick={() => item.records[0] && choose("both_hold", item.records[0].record, item.records[1]?.record)}>{actionLabel.both_hold}</button>
    {/if}
    {#if forgettable && item.records[0]}
      {@const record = item.records[0].record}
      <button class="btn sm danger" type="button" onclick={() => void copy(forgetPrompt(record, localNode), "forget")}>Forget</button>
    {/if}
    <button class="btn sm" class:ghost={reviewing} type="button" onclick={() => void copy(prompt, "review")}><Icon icon={copied === "review" ? CheckIcon : CopyIcon} size={14} />{words.action}</button>
    <span class="ri-n" class:bad={failure !== ""} role="status">
      {#if saving}Saving…
      {:else if failure}{failure}
      {:else if copied === "review"}Copied. Paste it into your agent{#if elsewhere.length}{" "}on {elsewhere.join(" and ")}{/if}.
      {:else if copied === "forget"}Copied. Your agent shows the memory and asks before removing it for good.
      {:else if copied === "no"}Copy this into your agent: <code>{shown}</code>
      {:else if elsewhere.length && !reviewing}Saved on {elsewhere.join(" and ")}: run it there.{/if}
    </span>
  </div>
</article>

<Dialog.Root open={asking !== null} onOpenChange={(open) => { if (!open) asking = null; }}>
  <Dialog.Content class="h-fit w-[min(460px,94vw)] p-5" aria-describedby={undefined}>
    {#if asking}
      {@const leaving = asking.action === "holds" ? asking.other : asking.record}
      <Dialog.Title>{asking.action === "holds" ? "This one holds?" : "Withdraw this memory?"}</Dialog.Title>
      {#if asking.action === "holds"}<p class="ri-q">“{statementOf(asking.record)}” stays. This one is withdrawn:</p>{/if}
      <blockquote>“{statementOf(leaving)}”</blockquote>
      <p class="ri-q">Agents on every machine stop seeing it. It stays in Memory as withdrawn; nothing is deleted.</p>
      <div class="ri-a">
        <button class="btn p" type="button" onclick={confirmed}>{asking.action === "holds" ? actionLabel.holds : actionLabel.withdraw}</button>
        <Dialog.Close class="btn">Cancel</Dialog.Close>
      </div>
    {/if}
  </Dialog.Content>
</Dialog.Root>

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
    border-left-color: var(--status-needs-you);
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
  .ri-n.bad {
    color: var(--text-strong);
  }
  .ri-h {
    align-self: flex-start;
  }
  .ri-q {
    margin: 10px 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--text-muted);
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
