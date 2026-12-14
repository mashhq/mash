<script lang="ts">
import CheckIcon from "phosphor-svelte/lib/CheckIcon";
import CopyIcon from "phosphor-svelte/lib/CopyIcon";
import RepeatIcon from "phosphor-svelte/lib/RepeatIcon";
import Icon from "$lib/components/Icon.svelte";
import { draftLanguage } from "../lib/draftLanguage";
import type { Automation, ReflectionContext } from "../lib/reflection";
import { evidenceTint, projectTints, sectionIcons } from "../lib/reflectionTints";
import Code from "./Code.svelte";
import ReflectionEvidence from "./ReflectionEvidence.svelte";
import TopicTile from "./TopicTile.svelte";

// "You keep asking for this": what the person asked agents for again and
// again, as Mash counted it, and a draft that could ask for them: a rule, a
// skill, a hook, a script or a note. The draft is text to copy and adapt;
// the dashboard installs nothing. Each draft is tall, so a long list shows
// its first two and the rest on request, below them, so nothing above moves.
// An item's tile takes the colour of the project it was asked in, when one.
let {
  automations,
  context,
  opened = [],
  expanded = false,
}: {
  automations: readonly Automation[];
  context: ReflectionContext;
  /** Which items show their messages at first, by position; for stories. */
  opened?: readonly number[];
  /** Whether a long list is shown whole at first; for stories. */
  expanded?: boolean;
} = $props();
const FIRST = 2;
let all = $state(false);
$effect(() => {
  all = expanded;
});
// Hiding a single item saves nothing, so a list one longer is shown whole.
const listed = $derived(
  all || automations.length <= FIRST + 1 ? automations : automations.slice(0, FIRST),
);
const tints = $derived(projectTints(context));
let open = $state<readonly number[]>([]);
let copied = $state<number | null>(null);
$effect(() => {
  open = opened;
});
function toggle(index: number): void {
  open = open.includes(index) ? open.filter((item) => item !== index) : [...open, index];
}
async function copy(index: number, text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    copied = index;
  } catch {
    copied = null;
  }
}
const kinds: Record<Automation["automation"]["kind"], string> = {
  agents_md_rule: "AGENTS.md rule",
  skill: "Skill",
  hook: "Hook",
  script: "Script",
  memory: "Memory",
};
</script>

<section class="card asks" aria-labelledby="reflection-asks">
  <h2 class="eyebrow" id="reflection-asks"><Icon icon={RepeatIcon} size={14} />You keep asking for this</h2>
  {#each listed as item, index (index)}
    {@const on = open.includes(index)}
    <article>
      <div class="tiled"><TopicTile icon={item.icon} fallback={sectionIcons.repeat} tint={evidenceTint(context, item.evidence, tints)} /><div><p class="lead">{item.instruction}</p><p class="count">{item.times} times in {item.chats} {item.chats === 1 ? "chat" : "separate chats"}</p></div></div>
      <button class="toggle" type="button" aria-expanded={on} onclick={() => toggle(index)}>{on ? "Hide" : "See"} the {item.evidence.length === 1 ? "message" : `${item.evidence.length} messages`}</button>
      {#if on}<ReflectionEvidence evidence={item.evidence} {context} />{/if}
      <div class="draft">
        <div class="head"><span class="mchip">{kinds[item.automation.kind]}</span><b>{item.automation.title}</b></div>
        <p>{item.automation.detail}</p>
        <Code text={item.automation.draft} language={draftLanguage(item.automation)} wrap class="draft-code" />
        <button class="btn" type="button" onclick={() => void copy(index, item.automation.draft)}><Icon icon={copied === index ? CheckIcon : CopyIcon} size={15} />{copied === index ? "Copied" : "Copy draft"}</button>
      </div>
    </article>
  {/each}
  {#if listed.length < automations.length}
    <button class="toggle more" type="button" onclick={() => (all = true)}>Show {automations.length - listed.length} more</button>
  {/if}
</section>

<style>
  .asks { display: grid; gap: 16px; }
  h2 { display: flex; align-items: center; gap: 6px; margin: 0; }
  article { display: grid; gap: 8px; }
  article + article { padding-top: 16px; border-top: var(--border-outline); }
  .tiled { display: grid; grid-template-columns: auto minmax(0, 1fr); align-items: start; gap: 12px; }
  .tiled > div { display: grid; gap: 4px; min-width: 0; }
  .lead { color: var(--text-strong); font-size: 15px; font-weight: var(--weight-strong); line-height: 1.4; }
  p { margin: 0; color: var(--text-muted); font-size: 13px; line-height: 1.55; }
  .count { font-size: 12.5px; font-variant-numeric: tabular-nums; }
  .toggle { justify-self: start; padding: 2px 0; border: 0; background: none; color: var(--text-body); font-weight: var(--weight-label); text-decoration: underline; text-decoration-color: var(--link-line); cursor: pointer; }
  .draft { display: grid; gap: 8px; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-well); }
  .head { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; }
  .head b { color: var(--text-body); font-weight: var(--weight-label); }
  .mchip { font-size: 11.5px; }
  .draft :global(.draft-code) { margin: 0; padding: 10px 12px; max-height: 220px; min-width: 0; overflow: auto; border-radius: var(--radius-5); background: var(--surface-muted); color: var(--text-strong); font: 12px/1.55 var(--type-mono); white-space: pre-wrap; overflow-wrap: anywhere; }
  .btn { justify-self: start; }
  .more { padding-top: 12px; border-top: var(--border-outline); width: 100%; text-align: left; }
</style>
