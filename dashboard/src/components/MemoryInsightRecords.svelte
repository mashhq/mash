<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { type Asked, agentLabel, dateLabel } from "../lib/memoryInsights";
import { recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint } from "../lib/topicIcons";
import TopicTile from "./TopicTile.svelte";

// The records behind a chart's mark on the Insights Memory tab: each opens
// its own page, behind a tile in its kind's colour (the charts' rows carry no
// topic icon, so the kind's own glyph is drawn). With `reads`, a row also says
// how often agents asked for it.
let {
  title,
  items,
  timeZone,
  reads = false,
  limit = 12,
}: {
  title: string;
  items: readonly Asked[];
  /** The zone the dates shown are in. */
  timeZone: string;
  /** Say how often each was asked for, by which agents, and shown unasked. */
  reads?: boolean;
  /** How many to list before "Show all". */
  limit?: number;
} = $props();
let all = $state(false);
const shown = $derived(all ? items : items.slice(0, limit));
const times = (count: number) => `${count.toLocaleString()} ${count === 1 ? "time" : "times"}`;
function readLine(item: Asked): string {
  const parts = [
    item.asked
      ? `Asked for ${times(item.asked)}${
          item.agents.some((agent) => agent.agent)
            ? ` by ${item.agents
                .filter((agent) => agent.agent)
                .map((agent) =>
                  item.agents.length > 1
                    ? `${agentLabel(agent.agent)} (${agent.asked.toLocaleString()})`
                    : agentLabel(agent.agent),
                )
                .join(", ")}`
            : ""
        }`
      : "Not asked for",
  ];
  if (item.lastAskedAt !== null) parts.push(`last on ${dateLabel(item.lastAskedAt, timeZone)}`);
  if (item.shown) parts.push(`shown by Ragabond's plugin ${times(item.shown)}`);
  return parts.join(" · ");
}
</script>

<section class="records" aria-label={title}>
  <h4>{title}</h4>
  <ul>
    {#each shown as item (item.record.key)}
      <li>
        <TopicTile icon={null} fallback={kindFallback[item.record.kind] ?? "pencil-simple"} tint={kindTint(item.record.kind)} dim={item.record.state === "superseded" || item.record.state === "withdrawn"} compact />
        <a href={recordHref(item.record.id, item.record.node)}>
          <span class="statement">{item.record.statement}</span>
          <span class="meta">{item.record.project} · {item.record.kind} · saved {dateLabel(item.record.savedAt, timeZone)}{item.record.state === "superseded" ? " · replaced since" : item.record.state === "withdrawn" ? " · withdrawn since" : ""}</span>
          {#if reads}<span class="meta">{readLine(item)}</span>{/if}
        </a>
        <Icon icon={CaretRightIcon} size={14} />
      </li>
    {/each}
  </ul>
  {#if items.length > shown.length}<button class="btn sm" type="button" onclick={() => (all = true)}>Show all {items.length.toLocaleString()}</button>{/if}
</section>

<style>
  .records { display: grid; gap: 8px; margin-top: 16px; padding-top: 14px; border-top: var(--border-divider); }
  h4 { margin: 0; color: var(--text-strong); font-size: 13px; font-weight: var(--weight-strong); }
  ul { display: grid; gap: 6px; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; gap: 10px; padding: 10px 12px; border: var(--border-outline); border-radius: var(--radius-6); background: var(--surface-page); color: var(--text-muted); }
  li:hover { background: var(--surface-hover); }
  a { display: grid; gap: 3px; flex: 1; min-width: 0; text-decoration: none; }
  .statement { color: var(--text-strong); font-size: 13.5px; line-height: 1.45; overflow-wrap: anywhere; }
  .meta { color: var(--text-muted); font-size: 12px; line-height: 1.45; overflow-wrap: anywhere; }
  button { justify-self: start; }
</style>
