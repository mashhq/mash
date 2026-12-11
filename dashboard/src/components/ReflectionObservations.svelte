<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import type { Observation, ReflectionContext } from "../lib/reflection";
import { evidenceTint, projectTints, sectionIcons } from "../lib/reflectionTints";
import ReflectionEvidence from "./ReflectionEvidence.svelte";
import TopicTile from "./TopicTile.svelte";

// "Where you work well": what the writer noticed, each opening onto the
// messages it rests on. Observations, never scores. Its tile takes the
// colour of the project its messages are from, when they share one.
let {
  observations,
  context,
  opened = [],
}: {
  observations: readonly Observation[];
  context: ReflectionContext;
  /** Which are open at first, by position; for stories. */
  opened?: readonly number[];
} = $props();
let open = $state<readonly number[]>([]);
$effect(() => {
  open = opened;
});
const tints = $derived(projectTints(context));
function toggle(index: number): void {
  open = open.includes(index) ? open.filter((item) => item !== index) : [...open, index];
}
</script>

<section class="card well" aria-labelledby="reflection-well">
  <h2 class="eyebrow" id="reflection-well">Where you work well</h2>
  {#each observations as observation, index (index)}
    {@const on = open.includes(index)}
    <div class="obs">
      <button type="button" aria-expanded={on} onclick={() => toggle(index)}><TopicTile icon={observation.icon} fallback={sectionIcons.strength} tint={evidenceTint(context, observation.evidence, tints)} /><span class="txt"><b>{observation.title}</b><small>{observation.detail}</small></span><Icon icon={CaretRightIcon} size={14} /></button>
      {#if on}<ReflectionEvidence evidence={observation.evidence} {context} />{/if}
    </div>
  {/each}
</section>

<style>
  .well { display: grid; gap: 10px; }
  h2 { margin: 0 0 2px; }
  .obs { display: grid; gap: 8px; }
  button { display: flex; align-items: flex-start; gap: 12px; width: 100%; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); color: var(--text-body); text-align: left; cursor: pointer; }
  button:hover { background: var(--surface-hover); }
  .txt { display: grid; flex: 1; gap: 4px; min-width: 0; }
  b { color: var(--text-strong); font-weight: var(--weight-label); line-height: 1.45; }
  small { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  button > :global(svg) { flex: none; margin-top: 3px; transition: transform 0.15s; }
  button[aria-expanded="true"] > :global(svg) { transform: rotate(90deg); }
</style>
