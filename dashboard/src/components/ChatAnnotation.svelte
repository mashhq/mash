<script lang="ts">
// Beside a chat: what a model noted of it when the person had it annotated,
// its goal, how it ended, where it got stuck and the choices the person made,
// each leading to the message it rests on, opened and marked. Closed it is
// one quiet line; a note says when the chat changed since, or why it was not
// annotated. The way to annotate it sits in the heading.
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import NotepadIcon from "phosphor-svelte/lib/NotepadIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { type Annotation, facts, label } from "../lib/annotations";

let {
  annotation,
  open = false,
  messageHref,
  action,
}: {
  annotation: Annotation | null | undefined;
  /** Whether the notes start open; the reader opens them otherwise. */
  open?: boolean;
  /** Where a cited message is shown, opened and marked. */
  messageHref: (message: string) => string;
  /** The control that annotates this chat, when annotation is set up. */
  action?: Snippet | undefined;
} = $props();
const goal = $derived(annotation ? facts(annotation, "goal")[0] : undefined);
const outcome = $derived(annotation ? facts(annotation, "outcome")[0] : undefined);
const friction = $derived(annotation ? facts(annotation, "friction") : []);
const choices = $derived(annotation ? facts(annotation, "choice") : []);
const named = (fact: (typeof friction)[number]): string =>
  fact.claim.facet === "goal"
    ? label(fact.claim.category)
    : fact.claim.facet === "outcome"
      ? label(fact.claim.value)
      : fact.claim.facet === "choice"
        ? `${label(fact.claim.kind)} · ${fact.claim.subject}`
        : "";
const summary = $derived(
  [
    goal ? named(goal) : "",
    outcome ? named(outcome).toLowerCase() : "",
    friction.length ? `${friction.length} snag${friction.length === 1 ? "" : "s"}` : "",
    choices.length ? `${choices.length} choice${choices.length === 1 ? "" : "s"}` : "",
  ]
    .filter(Boolean)
    .join(" · "),
);
</script>

{#if annotation || action}
<div class="ann">
  <h2 class="cs-h"><span><Icon icon={NotepadIcon} size={14} />Notes on this chat</span>{#if action}{@render action()}{/if}</h2>
  {#if annotation?.state === "failed" || annotation?.state === "excluded"}
    <p class="note">{annotation.state === "failed" ? "Not annotated: " : ""}{annotation.reason ?? "No notes for this chat."}</p>
  {:else if annotation}
    <details class="fold lite" {open}>
      <summary><Icon icon={CaretRightIcon} class="cv" size={14} /><span>{summary}</span></summary>
      <div class="body">
        {#each [goal, outcome, ...friction, ...choices].filter((fact) => fact !== undefined) as fact (fact.message_id + fact.statement)}
          <a class="fact" href={messageHref(fact.message_id)} title="Show the message">
            <small>{fact.claim.facet === "friction" ? "Snag" : fact.claim.facet === "goal" ? "Goal" : fact.claim.facet === "outcome" ? "Outcome" : "Choice"}{#if named(fact)} · {named(fact)}{/if}</small>
            <span>{fact.statement}</span>
          </a>
        {/each}
      </div>
    </details>
    {#if annotation.state === "stale"}<p class="note">Written before the chat changed.</p>{/if}
  {/if}
</div>
{/if}

<style>
  .ann {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cs-h {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 32px;
    margin-top: 14px;
    padding: 6px 8px 4px;
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-faint);
  }
  .cs-h > span {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }
  details {
    padding: 0 8px;
  }
  summary {
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--text-muted);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-top: 6px;
  }
  .fact {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px;
    border-radius: var(--radius-6);
    color: var(--text-strong);
    font-size: 12.5px;
    line-height: 1.45;
  }
  .fact:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .fact small {
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .note {
    margin: 0;
    padding: 0 8px;
    font-size: 12px;
    color: var(--text-faint);
  }
</style>
