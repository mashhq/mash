<script lang="ts">
// Beside a chat: what a model noted of it when the person had it annotated,
// its goal, how it ended, where it got stuck, the choices the person made
// and the topics it was about (with the broader topics each was grouped
// under, once it was), each leading to the message it rests on, opened and
// marked. Closed it is
// one quiet line; a note says when the chat changed since, or why it was not
// annotated. The way to annotate it sits in the heading.
//
// Where the dashboard takes the person's decisions, each note has a menu to
// correct it: another goal or outcome, or a friction moment or choice that
// does not hold removed; and the notes as a whole can be marked wrong. A
// correction is the person's and stays until the chat changes; no model
// sees it.
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import DotsThreeIcon from "phosphor-svelte/lib/DotsThreeIcon";
import NotepadIcon from "phosphor-svelte/lib/NotepadIcon";
import TrashIcon from "phosphor-svelte/lib/TrashIcon";
import XCircleIcon from "phosphor-svelte/lib/XCircleIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import * as DropdownMenu from "$lib/components/ui/dropdown-menu";
import {
  type Annotation,
  type ChatSubject,
  type ChatTopic,
  type Correction,
  type Fact,
  facts,
  goals,
  label,
  outcomes,
  subjectName,
  topicPath,
} from "../lib/annotations";

let {
  annotation,
  topics: grouped,
  subjects,
  open = false,
  messageHref,
  action,
  oncorrect,
  correcting = false,
  failure = "",
  menu,
}: {
  annotation: Annotation | null | undefined;
  /** Where its topic phrases were grouped, when they were. */
  topics?: readonly ChatTopic[] | undefined;
  /** The subjects its choices' spellings were merged into. */
  subjects?: readonly ChatSubject[] | undefined;
  /** Whether the notes start open; the reader opens them otherwise. */
  open?: boolean;
  /** Where a cited message is shown, opened and marked. */
  messageHref: (message: string) => string;
  /** The control that annotates this chat, when annotation is set up. */
  action?: Snippet | undefined;
  /** Correct the notes, where this dashboard takes the person's decisions. */
  oncorrect?: ((correction: Correction) => void) | undefined;
  /** A correction is being written. */
  correcting?: boolean;
  /** Why the last correction was not written. */
  failure?: string;
  /** A note whose menu starts open (its place among the notes), for stories. */
  menu?: number | "notes" | undefined;
} = $props();
// Kept open while the reader corrects the notes, whatever is read again.
// svelte-ignore state_referenced_locally
let expanded = $state(open);
const goal = $derived(annotation ? facts(annotation, "goal")[0] : undefined);
const outcome = $derived(annotation ? facts(annotation, "outcome")[0] : undefined);
const friction = $derived(annotation ? facts(annotation, "friction") : []);
const choices = $derived(annotation ? facts(annotation, "choice") : []);
const topics = $derived(annotation ? facts(annotation, "topic") : []);
/** A choice's subject, with the subject it was merged into when that is named otherwise. */
const choiceSubject = (spelled: string): string => {
  const merged = subjectName(subjects, spelled);
  return merged ? `${merged} (${spelled})` : spelled;
};
const named = (fact: Fact): string =>
  fact.claim.facet === "goal"
    ? label(fact.claim.category)
    : fact.claim.facet === "outcome"
      ? label(fact.claim.value)
      : fact.claim.facet === "choice"
        ? `${label(fact.claim.kind)} · ${choiceSubject(fact.claim.subject)}`
        : fact.claim.facet === "topic"
          ? topicPath(grouped, fact.claim.phrase)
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
const shown = $derived(
  [goal, outcome, ...friction, ...choices, ...topics].filter((fact) => fact !== undefined),
);
/** A note's place among the notes, as a correction names it. */
const place = (fact: Fact): number => annotation?.facts.indexOf(fact) ?? -1;
const correctable = $derived(oncorrect !== undefined && annotation?.state === "current");
const kind = (fact: Fact): string =>
  fact.claim.facet === "friction"
    ? "Snag"
    : fact.claim.facet === "goal"
      ? "Goal"
      : fact.claim.facet === "outcome"
        ? "Outcome"
        : fact.claim.facet === "topic"
          ? "Topic"
          : "Choice";
function chooseGoal(value: string): void {
  const category = goals.find((known) => known === value);
  if (category) oncorrect?.({ kind: "goal", category });
}
function chooseOutcome(value: string): void {
  const chosen = outcomes.find((known) => known === value);
  if (chosen) oncorrect?.({ kind: "outcome", value: chosen });
}
</script>

{#if annotation || action}
<div class="ann">
  <h2 class="cs-h"><span><Icon icon={NotepadIcon} size={14} />Notes on this chat</span>{#if action}{@render action()}{/if}</h2>
  {#if annotation?.state === "failed" || annotation?.state === "excluded"}
    <p class="note">{annotation.state === "failed" ? "Not annotated: " : ""}{annotation.reason ?? "No notes for this chat."}</p>
  {:else if annotation}
    <details class="fold lite" bind:open={expanded}>
      <summary><Icon icon={CaretRightIcon} class="cv" size={14} /><span>{summary}</span></summary>
      <div class="body">
        {#each shown as fact (place(fact))}
          <div class="row">
            <a class="fact" href={messageHref(fact.message_id)} title="Show the message">
              <small>{kind(fact)}{#if named(fact)} · {named(fact)}{/if}</small>
              <span>{fact.statement}</span>
            </a>
            {#if correctable}
              <div class="anchor">
                <DropdownMenu.Root open={menu === place(fact)}>
                  <DropdownMenu.Trigger class="more" disabled={correcting} aria-label={`Correct this ${kind(fact).toLowerCase()}`}><Icon icon={DotsThreeIcon} size={15} /></DropdownMenu.Trigger>
                  <DropdownMenu.ContentStatic class="right-0 w-[200px]" aria-label={`Correct this ${kind(fact).toLowerCase()}`}>
                    {#if fact.claim.facet === "goal"}
                      <DropdownMenu.RadioGroup value={fact.claim.category} onValueChange={chooseGoal}>
                        {#each goals as category (category)}
                          <DropdownMenu.RadioItem value={category}>{label(category)}</DropdownMenu.RadioItem>
                        {/each}
                      </DropdownMenu.RadioGroup>
                    {:else if fact.claim.facet === "outcome"}
                      <DropdownMenu.RadioGroup value={fact.claim.value} onValueChange={chooseOutcome}>
                        {#each outcomes as value (value)}
                          <DropdownMenu.RadioItem {value}>{label(value)}</DropdownMenu.RadioItem>
                        {/each}
                      </DropdownMenu.RadioGroup>
                    {:else}
                      <DropdownMenu.Item onSelect={() => oncorrect?.({ kind: "remove", fact: place(fact) })}><Icon icon={TrashIcon} size={15} />Does not hold</DropdownMenu.Item>
                    {/if}
                  </DropdownMenu.ContentStatic>
                </DropdownMenu.Root>
              </div>
            {/if}
          </div>
        {/each}
        {#if correctable}
          <div class="anchor wrong">
            <DropdownMenu.Root open={menu === "notes"}>
              <DropdownMenu.Trigger class="quiet" disabled={correcting}>These notes are wrong</DropdownMenu.Trigger>
              <DropdownMenu.ContentStatic class="w-[230px]" aria-label="These notes are wrong">
                <DropdownMenu.Item onSelect={() => oncorrect?.({ kind: "wrong" })}><Icon icon={XCircleIcon} size={15} />Mark all of them wrong</DropdownMenu.Item>
              </DropdownMenu.ContentStatic>
            </DropdownMenu.Root>
          </div>
        {/if}
      </div>
    </details>
    {#if annotation.state === "stale"}<p class="note">Written before the chat changed.</p>
    {:else if annotation.source === "person"}<p class="note">Corrected by you.</p>
    {:else if annotation.annotator_version < 2}<p class="note">Written by an earlier annotator from excerpts; annotate again for notes by chapter.</p>{/if}
  {/if}
  {#if failure}<p class="note failure" role="alert">{failure}</p>{/if}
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
  .row {
    display: flex;
    align-items: flex-start;
    gap: 2px;
  }
  .fact {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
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
  .anchor {
    position: relative;
    flex: none;
  }
  .anchor :global(.more) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    margin-top: 4px;
    border-radius: var(--radius-6);
    color: var(--text-faint);
    opacity: 0;
  }
  .row:hover :global(.more),
  .anchor :global(.more:focus-visible),
  .anchor :global(.more[data-state="open"]) {
    opacity: 1;
  }
  .anchor :global(.more:hover) {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  @media (hover: none) {
    .anchor :global(.more) {
      opacity: 1;
    }
  }
  .wrong {
    align-self: flex-start;
    margin: 2px 0 0 6px;
  }
  .wrong :global(.quiet) {
    font-size: 11.5px;
    color: var(--text-faint);
  }
  .wrong :global(.quiet:hover) {
    color: var(--text-strong);
  }
  .note {
    margin: 0;
    padding: 0 8px;
    font-size: 12px;
    color: var(--text-faint);
  }
  .failure {
    color: var(--status-bad-text);
  }
</style>
