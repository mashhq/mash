<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agentNamed, agents } from "../lib/agents";
import type { LeanedOn } from "../lib/reflection";
import { chatHref, recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint } from "../lib/topicIcons";
import TopicTile from "./TopicTile.svelte";

// "What agents leaned on": the records agents asked Mash for most in the
// month, counted from the service's usage log, each with the agents that
// asked and the way to the record and to the message it rests on. They may
// have been saved in any month. Mash counts them; Mashy never reads them. A
// record's tile shows its topic, tinted by its kind.
let {
  leaned,
  periodName = "month",
}: { leaned: readonly LeanedOn[]; periodName?: "month" | "period" } = $props();
const named = (agent: string): string => {
  const known = agentNamed(agent);
  return known ? agentInfo(known).name : agent;
};
const times = (count: number) => `${count.toLocaleString()} ${count === 1 ? "time" : "times"}`;
</script>

<section class="card leaned" aria-labelledby="reflection-leaned">
  <h2 class="eyebrow" id="reflection-leaned">What agents leaned on</h2>
  <p class="lede">The memory your agents asked Ragabond for most this {periodName}.</p>
  <ul>
    {#each leaned as item (item.record.source_id + item.record.record_id)}
      <li>
        <TopicTile icon={item.record.icon} fallback={kindFallback[item.record.kind] ?? "pencil-simple"} tint={kindTint(item.record.kind)} compact />
        <p class="statement">{item.record.statement}{item.record.truncated ? "…" : ""}</p>
        <p class="meta">Asked for {times(item.asked)}{item.agents.length ? ` by ${item.agents.map(named).join(", ")}` : ""}{item.record.project ? ` · ${item.record.project}` : ""}</p>
        <p class="where">
          <a href={recordHref(item.record.record_id, item.record.node)}>Open the memory<Icon icon={CaretRightIcon} size={13} /></a>
          {#if item.record.evidence}<a href={chatHref(item.record.evidence.chat_id, item.record.node, item.record.evidence.message_id)}>Open the message it rests on<Icon icon={CaretRightIcon} size={13} /></a>{/if}
        </p>
      </li>
    {/each}
  </ul>
  <p class="note">Counted by Ragabond from its usage log: an agent recalling, listing or looking up a record. Ragabond's plugin showing one unasked is not counted.</p>
</section>

<style>
  .leaned { display: grid; gap: 12px; }
  h2, p, ul { margin: 0; }
  ul { display: grid; gap: 8px; padding: 0; list-style: none; }
  li { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 5px 12px; padding: 12px 14px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); }
  li > :global(.tt) { grid-row: 1 / span 3; }
  li > p { grid-column: 2; }
  .lede { color: var(--text-body); font-size: 15px; line-height: 1.5; }
  .statement { color: var(--text-strong); font-size: 13.5px; line-height: 1.5; overflow-wrap: anywhere; }
  .meta { color: var(--text-muted); font-size: 12.5px; overflow-wrap: anywhere; }
  .where { display: flex; flex-wrap: wrap; gap: 4px 14px; font-size: 12px; }
  .where a { display: inline-flex; align-items: center; gap: 4px; color: var(--text-body); text-decoration-color: var(--link-line); }
  .note { color: var(--text-faint); font-size: 12.5px; line-height: 1.5; }
</style>
