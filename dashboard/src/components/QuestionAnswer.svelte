<script lang="ts">
import { coverageNote } from "../lib/coverage";
import { type QuestionAnswer, questionEstimateLine } from "../lib/reportDocuments";
import { chatHref } from "../lib/route.svelte";
import CoverageNote from "./CoverageNote.svelte";

// An answer to the person's own question: its parts, each with the
// messages it rests on; how each rung of it was made, cheapest first, with
// proxies named; what the notes cover; what history does not record; and,
// behind a fold, the steps that ran. When reading chats waits for approval,
// the estimate and the one button that approves exactly it.
let {
  answer,
  stale = false,
  approving = false,
  onapprove = undefined,
}: {
  answer: QuestionAnswer;
  stale?: boolean;
  approving?: boolean;
  onapprove?: ((token: string) => void) | undefined;
} = $props();
const quote = (text: string) => (text.length > 120 ? `${text.slice(0, 119)}…` : text);
const stepNames: Readonly<Record<string, string>> = {
  memory: "Saved memory",
  measure: "Counted",
  facts: "Stored notes on chats",
  notes: "Chapter notes",
  summaries: "Chat summaries",
  topics: "Topics",
  group: "Grouped similar phrases",
  sequence: "Steps that recur in order",
  read: "A model read the findings",
  read_chats: "A model read chats",
  unrecorded: "Not recorded",
};
const states: Readonly<Record<string, string>> = {
  done: "",
  waiting: "waits for your approval",
  yours: "left for you",
  failed: "failed",
};
const covered = $derived(coverageNote(answer.coverage));
</script>

<div class="answer">
  {#if answer.parts.length}
    {#each answer.parts as part, index (index)}
      <p class="part">{part.text}{#each part.citations as citation, at (at)}{#if citation.chat_id}<a class="cite" href={chatHref(citation.chat_id, citation.node ?? "", citation.message_id ?? "")} title={citation.quote ? quote(citation.quote) : "Open the message"}>{at + 1}</a>{/if}{/each}</p>
    {/each}
  {:else if !answer.pending}
    <p class="part muted">Nothing the steps found answers this question.</p>
  {/if}
  {#if answer.pending}
    <div class="pending" role="status">
      <p>{questionEstimateLine(answer.pending)} Nothing has been sent yet.</p>
      {#if onapprove}<button type="button" class="btn" disabled={approving} onclick={() => answer.pending && onapprove?.(answer.pending.token)}>{approving ? "Reading…" : `Read ${answer.pending.chats.toLocaleString()} chat${answer.pending.chats === 1 ? "" : "s"}`}</button>{/if}
    </div>
  {/if}
  {#each answer.unrecorded as missing (missing)}<p class="muted">Not recorded: {missing}</p>{/each}
  <footer class="how">
    {#each answer.how as line (line.rung + line.label)}<p>{line.label}{#if line.proxy}{" · a proxy"}{/if}</p>{/each}
    {#if answer.reused}<p>Answered before; history has not changed since.</p>{/if}
    {#if stale}<p>History has changed since this was answered.</p>{/if}
    {#if covered}<CoverageNote coverage={answer.coverage} />{/if}
    <details class="steps">
      <summary>How this was answered</summary>
      <ol>
        {#each answer.steps as step (step.id)}
          <li>
            <span>{stepNames[step.method] ?? step.method}{#if states[step.state]} · {states[step.state]}{/if}</span>
            <small>{step.items.length.toLocaleString()} found{#if step.figures.length} · {step.figures.length.toLocaleString()} numbers{/if}{#if step.chats} · from {step.chats.toLocaleString()} chats{/if}{#if step.truncated} · more than shown{/if}</small>
            {#if step.proxy}<small>Stands in for: {step.proxy}</small>{/if}
            {#if step.reason && step.state === "failed"}<small>{step.reason}</small>{/if}
          </li>
        {/each}
      </ol>
      {#if answer.spend.requests}<p>{answer.spend.requests.toLocaleString()} model request{answer.spend.requests === 1 ? "" : "s"}, {(answer.spend.input_tokens + answer.spend.output_tokens).toLocaleString()} tokens{#if answer.spend.cost_usd != null}, about US${answer.spend.cost_usd.toFixed(2)}{/if}.</p>{/if}
    </details>
  </footer>
</div>

<style>
  .answer { display: grid; gap: 10px; min-width: 0; }
  p { margin: 0; }
  .part { color: var(--text-body); font-size: 14px; line-height: 1.6; overflow-wrap: anywhere; }
  .muted, .how p, small { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .cite { margin-left: 3px; color: var(--text-muted); font-size: 11px; vertical-align: super; text-decoration: none; }
  .cite:hover { color: var(--text-strong); }
  .pending { display: grid; gap: 8px; justify-items: start; padding: 12px; border: var(--border-outline); border-radius: var(--radius-4); }
  .pending p { color: var(--text-body); font-size: 13px; line-height: 1.5; }
  .how { display: grid; gap: 4px; }
  .steps { color: var(--text-muted); font-size: 12px; }
  summary { cursor: pointer; width: fit-content; }
  ol { display: grid; gap: 6px; margin: 6px 0; padding-left: 18px; }
  li { display: grid; gap: 2px; }
</style>
