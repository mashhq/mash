<script lang="ts">
import WarningCircleIcon from "phosphor-svelte/lib/WarningCircleIcon";
import Icon from "$lib/components/Icon.svelte";
import type { FixAction, Friction, ReflectionContext } from "../lib/reflection";
import { type ActionSheet, actionLabel, actionSheet } from "../lib/reflectionActions";
import { sectionIcons } from "../lib/reflectionTints";
import ReflectionActionSheet from "./ReflectionActionSheet.svelte";
import ReflectionEvidence from "./ReflectionEvidence.svelte";
import TopicTile from "./TopicTile.svelte";

// "Friction and fixes": what kept slowing the work, the messages that show
// it, and how to get around it. Each fix's action opens a sheet with its
// text; the dashboard writes nothing, and the agent it hands to asks first.
// A friction item's tile is neutral and its fix's is the action colour.
let {
  frictions,
  context,
  opened = [],
  sheetAt,
}: {
  frictions: readonly Friction[];
  context: ReflectionContext;
  /** Which items show their messages at first, by position; for stories. */
  opened?: readonly number[];
  /** A fix's action whose sheet is open at first, [item, action]; for stories. */
  sheetAt?: readonly [number, number] | undefined;
} = $props();
// How much pushback the decision service counted; without one, nothing was.
const counted = $derived(context.friction);
const plural = (count: number, word: string): string => `${count} ${word}${count === 1 ? "" : "s"}`;
let open = $state<readonly number[]>([]);
let sheet = $state<ActionSheet | null>(null);
let sheetOpen = $state(false);
$effect(() => {
  open = opened;
});
function toggle(index: number): void {
  open = open.includes(index) ? open.filter((item) => item !== index) : [...open, index];
}
function show(action: FixAction, friction: Friction): void {
  sheet = actionSheet(action, context, friction.evidence);
  sheetOpen = true;
}
$effect(() => {
  if (!sheetAt) return;
  const friction = frictions[sheetAt[0]];
  const action = friction?.fix.actions[sheetAt[1]];
  if (friction && action) show(action, friction);
});
</script>

<section class="card friction" aria-labelledby="reflection-friction">
  <h2 class="eyebrow" id="reflection-friction"><Icon icon={WarningCircleIcon} size={14} />Friction and fixes</h2>
  {#if counted}
    <p class="count">You pushed back on the agent in {plural(counted.pushback.prompts, "prompt")} of {counted.prompts_scored}, across {plural(counted.pushback.chats, "chat")}.</p>
  {:else}
    <p class="count">Bondito read these from your chats; nothing was counted. Counting friction needs a <a class="a" href="https://ragabond.ai/configuration/#friction-decisions" target="_blank" rel="noreferrer">decision service</a>.</p>
  {/if}
  {#each frictions as friction, index (index)}
    {@const on = open.includes(index)}
    <article>
      <div class="tiled"><TopicTile icon={friction.icon} fallback={sectionIcons.friction} /><div><p class="lead">{friction.title}</p><p>{friction.detail}</p></div></div>
      {#if friction.evidence.length}
        <button class="toggle" type="button" aria-expanded={on} onclick={() => toggle(index)}>{on ? "Hide" : "See"} the {friction.evidence.length === 1 ? "message" : `${friction.evidence.length} messages`}</button>
        {#if on}<ReflectionEvidence evidence={friction.evidence} {context} />{/if}
      {/if}
      <div class="fix">
        <div class="tiled"><TopicTile icon={friction.fix.icon} fallback={sectionIcons.fix} tint="fix" compact /><div><p class="fix-title">{friction.fix.title}</p><p>{friction.fix.detail}</p></div></div>
        {#if friction.fix.actions.length}
          <div class="actions">{#each friction.fix.actions as action, position (position)}<button class="btn" class:p={position === 0} type="button" onclick={() => show(action, friction)}>{actionLabel(action)}</button>{/each}</div>
        {/if}
      </div>
    </article>
  {/each}
</section>

<ReflectionActionSheet {sheet} bind:open={sheetOpen} />

<style>
  .friction { display: grid; gap: 16px; border-color: var(--linked-line); }
  h2 { display: flex; align-items: center; gap: 6px; margin: 0; }
  article { display: grid; gap: 8px; }
  article + article { padding-top: 16px; border-top: var(--border-outline); }
  .tiled { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: start; gap: 12px; }
  .tiled > div { display: grid; gap: 6px; min-width: 0; }
  .count { font-size: 13px; }
  .lead { margin: 0; color: var(--text-strong); font-size: 16px; font-weight: var(--weight-strong); line-height: 1.4; letter-spacing: -0.015em; }
  p { margin: 0; color: var(--text-muted); font-size: 13.5px; line-height: 1.6; }
  .toggle { justify-self: start; padding: 2px 0; border: 0; background: none; color: var(--text-body); font-weight: var(--weight-label); text-decoration: underline; text-decoration-color: var(--link-line); cursor: pointer; }
  .fix { display: grid; gap: 6px; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-well); }
  .fix-title { color: var(--text-body); font-weight: var(--weight-label); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 4px; }
</style>
