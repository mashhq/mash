<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import type { ProjectHabits, ReflectionContext } from "../lib/reflection";
import { projectTints, sectionIcons } from "../lib/reflectionTints";
import ReflectionEvidence from "./ReflectionEvidence.svelte";
import TopicTile from "./TopicTile.svelte";

// "Your habits by project": for each of the month's largest projects, what
// Mash counted there and the tendencies the writer saw in its own chats,
// each opening onto its messages. A project's tendencies wear its colour.
let {
  projects,
  context,
  opened = [],
}: {
  projects: readonly ProjectHabits[];
  context: ReflectionContext;
  /** Which tendencies are open at first, as "project/position"; for stories. */
  opened?: readonly string[];
} = $props();
let open = $state<readonly string[]>([]);
$effect(() => {
  open = opened;
});
function toggle(key: string): void {
  open = open.includes(key) ? open.filter((item) => item !== key) : [...open, key];
}
const tints = $derived(projectTints(context));
const counted = (name: string) => context.projects.find((project) => project.name === name);
const plural = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;
</script>

<section class="card habits" aria-labelledby="reflection-habits">
  <h2 class="eyebrow" id="reflection-habits">Your habits by project</h2>
  {#each projects as project (project.repository)}
    {@const facts = counted(project.repository)}
    <div class="project">
      <div class="head"><b>{project.repository}</b>{#if facts}<span>{plural(facts.person_chats, "chat")} · {plural(facts.prompts, "prompt")}{#if facts.interruptions}{` · ${plural(facts.interruptions.count, "interruption")}`}{/if}</span>{/if}</div>
      {#each project.tendencies as tendency, index (index)}
        {@const key = `${project.repository}/${index}`}
        {@const on = open.includes(key)}
        <button type="button" aria-expanded={on} onclick={() => toggle(key)}><TopicTile icon={tendency.icon} fallback={sectionIcons.habit} tint={tints(project.repository)} /><span class="txt"><b>{tendency.title}</b><small>{tendency.detail}</small></span><Icon icon={CaretRightIcon} size={14} /></button>
        {#if on}<ReflectionEvidence evidence={tendency.evidence} {context} />{/if}
      {/each}
    </div>
  {/each}
</section>

<style>
  .habits { display: grid; gap: 14px; }
  h2 { margin: 0; }
  .project { display: grid; gap: 8px; }
  .head { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 10px; }
  .head b { color: var(--text-strong); font-weight: var(--weight-strong); }
  .head span { color: var(--text-muted); font-size: 12.5px; font-variant-numeric: tabular-nums; }
  button { display: flex; align-items: flex-start; gap: 12px; width: 100%; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); color: var(--text-body); text-align: left; cursor: pointer; }
  button:hover { background: var(--surface-hover); }
  .txt { display: grid; flex: 1; gap: 4px; min-width: 0; }
  button b { color: var(--text-strong); font-weight: var(--weight-label); line-height: 1.45; }
  small { color: var(--text-muted); font-size: 12.5px; line-height: 1.5; }
  button > :global(svg) { flex: none; margin-top: 3px; transition: transform 0.15s; }
  button[aria-expanded="true"] > :global(svg) { transform: rotate(90deg); }
</style>
