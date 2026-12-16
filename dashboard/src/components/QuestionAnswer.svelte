<script lang="ts">
import { budgetLine, type QuestionAnswer } from "../lib/reportDocuments";
import { chatHref } from "../lib/route.svelte";
import AnnotateControl from "./AnnotateControl.svelte";
import QuestionHeader from "./QuestionHeader.svelte";

// An answer to the person's own question: the header every surface shows,
// the parts with the messages each rests on, what history does not
// record, other readings to re-ask by, and behind a fold the steps that
// ran. When reading chats waits for approval, the budget and the one
// button that approves it; beside a chat search, the offer to annotate
// those chats so the next such question is cheap. Saving keeps the
// method, never the answer.
let {
  answer,
  busy = false,
  saved = false,
  onapprove = undefined,
  onalternative = undefined,
  onsave = undefined,
  onwrong = undefined,
}: {
  answer: QuestionAnswer;
  busy?: boolean;
  /** The question has just been saved. */
  saved?: boolean;
  onapprove?: ((token: string) => void) | undefined;
  onalternative?: ((index: number) => void) | undefined;
  onsave?: (() => void) | undefined;
  onwrong?: (() => void) | undefined;
} = $props();
const quote = (text: string) => (text.length > 120 ? `${text.slice(0, 119)}…` : text);
const stepNames: Readonly<Record<string, string>> = {
  memory: "Saved memory",
  measure: "Counted",
  tally: "Counted by subject",
  facts: "Stored notes on chats",
  notes: "Chapter notes",
  summaries: "Chat summaries",
  topics: "Topics",
  references: "References counted",
  sql: "SQL a model wrote",
  filter_chats: "Chats narrowed",
  group_and_name: "Grouped similar phrases",
  sequence: "Steps that recur in order",
  extract: "A model extracted claims",
  read_chats: "A model read chats",
  read_search: "A model searched chats",
  unrecorded: "Not recorded",
};
const states: Readonly<Record<string, string>> = {
  done: "",
  waiting: "waits for your approval",
  yours: "left for you",
  skipped: "not run",
  failed: "failed",
};
const state = $derived(answer.header.state);
</script>

<div class="answer">
  <QuestionHeader header={answer.header} />
  {#if state === "unanswerable"}
    {#if answer.plan.reason}<p class="part">{answer.plan.reason}</p>{/if}
    {#if answer.plan.nearest.length}<p class="muted">Mash can answer: {answer.plan.nearest.join(" · ")}</p>{/if}
  {:else if state === "clarify" && !answer.steps.length}
    {#if answer.plan.nearest.length}<p class="muted">{answer.plan.nearest.join(" · ")}</p>{/if}
  {:else if answer.parts.length}
    {#each answer.parts as part, index (index)}
      <p class="part">{part.text}{#each part.citations as citation, at (at)}{#if citation.chat_id}<a class="cite" href={chatHref(citation.chat_id, citation.node ?? "", citation.message_id ?? "")} title={citation.quote ? quote(citation.quote) : "Open the message"}>{at + 1}</a>{/if}{/each}</p>
    {/each}
  {:else if !answer.pending}
    <p class="part muted">Nothing the steps found answers this question.</p>
  {/if}
  {#if answer.pending}
    <div class="box" role="status">
      <p>{budgetLine(answer.pending)} Nothing has been sent yet; it never spends more than this.</p>
      {#if onapprove}<button type="button" class="btn" disabled={busy} onclick={() => answer.pending && onapprove?.(answer.pending.token)}>{busy ? "Reading…" : "Approve and read"}</button>{/if}
    </div>
  {/if}
  {#if answer.annotate}
    <div class="box">
      <p>Annotating {answer.annotate.chats.length === 1 ? "this chat" : `these ${answer.annotate.chats.length.toLocaleString()} chats`}{answer.annotate.cost_usd != null ? ` (about US$${answer.annotate.cost_usd.toFixed(2)})` : ""} would let the next such question count from notes instead of reading chats.</p>
      <AnnotateControl target={{ chats: answer.annotate.chats.map((chat) => ({ id: chat.chat_id, node: chat.node })) }} />
    </div>
  {/if}
  {#each answer.unrecorded as missing (missing)}<p class="muted">Not recorded: {missing}</p>{/each}
  {#if answer.plan.alternatives.length && onalternative}
    <div class="readings" aria-label="Other readings">
      {#each answer.plan.alternatives as alternative, index (index)}
        <button type="button" class="btn" disabled={busy} onclick={() => onalternative?.(index)}>{alternative.interpretation}</button>
      {/each}
    </div>
  {/if}
  <details class="steps">
    <summary>How this was answered</summary>
    <ol>
      {#each answer.steps as step (step.id)}
        <li>
          <span>{stepNames[step.method] ?? step.method}{#if states[step.state]} · {states[step.state]}{/if}</span>
          <small>{step.items.length.toLocaleString()} found{#if step.figures.length} · {step.figures.length.toLocaleString()} numbers{/if}{#if step.chats} · from {step.chats.toLocaleString()} chats{/if}{#if step.truncated} · more than shown{/if}</small>
          {#if step.search}<small>Tested {step.search.tested.toLocaleString()} of {step.search.candidates.toLocaleString()} candidates; {step.search.relevant.toLocaleString()} relevant in {step.search.relevant_chats.toLocaleString()} chats; read {step.search.read.toLocaleString()}; stopped: {step.search.stopped}</small>{/if}
          {#if step.proxy}<small>Stands in for: {step.proxy}</small>{/if}
          {#if step.sql}<code>{step.sql}</code>{/if}
          {#if step.reason && step.state === "failed"}<small>{step.reason}</small>{/if}
        </li>
      {/each}
    </ol>
  </details>
  {#if onsave || onwrong}
    <div class="actions">
      {#if answer.offer_save && onsave}<button type="button" class="btn" disabled={busy || saved} onclick={() => onsave?.()}>{saved ? "Saved" : "Save this question"}</button>{/if}
      {#if onwrong && state === "answered"}<button type="button" class="btn" disabled={busy} onclick={() => onwrong?.()}>This answer is wrong</button>{/if}
    </div>
  {/if}
</div>

<style>
  .answer { display: grid; gap: 10px; min-width: 0; }
  p { margin: 0; }
  .part { color: var(--text-body); font-size: 14px; line-height: 1.6; overflow-wrap: anywhere; }
  .muted, small { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .cite { margin-left: 3px; color: var(--text-muted); font-size: 11px; vertical-align: super; text-decoration: none; }
  .cite:hover { color: var(--text-strong); }
  .box { display: grid; gap: 8px; justify-items: start; padding: 12px; border: var(--border-outline); border-radius: var(--radius-4); }
  .box p { color: var(--text-body); font-size: 13px; line-height: 1.5; }
  .readings, .actions { display: flex; flex-wrap: wrap; gap: 6px; min-width: 0; }
  .readings button { max-width: 100%; height: auto; white-space: normal; text-align: start; }
  .steps { color: var(--text-muted); font-size: 12px; }
  summary { cursor: pointer; width: fit-content; }
  ol { display: grid; gap: 6px; margin: 6px 0; padding-left: 18px; }
  li { display: grid; gap: 2px; }
  code { color: var(--text-muted); font-size: 11px; overflow-wrap: anywhere; }
</style>
