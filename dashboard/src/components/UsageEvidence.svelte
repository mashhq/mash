<script lang="ts">
import ArrowUpRightIcon from "phosphor-svelte/lib/ArrowUpRightIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agentNamed } from "../lib/agents";
import type { InsightResult } from "../lib/insights";
import { chatHref } from "../lib/route.svelte";

let { result }: { result: InsightResult } = $props();
const chats = $derived.by(() => {
  const columns = result.columns.map((column) => column.name);
  return result.rows.flatMap((row) => {
    const value = (name: string) => row[columns.indexOf(name)];
    const id = value("chat_id");
    const machine = value("node_id");
    const source = value("source_id");
    if (typeof id !== "string" || typeof machine !== "string" || typeof source !== "string")
      return [];
    const agent = agentNamed(String(value("agent")));
    const date = value("last_activity");
    return [
      {
        key: JSON.stringify([source, id]),
        href: chatHref(id, machine),
        title: String(value("title") || "Untitled conversation"),
        agent: agent ? agentInfo(agent).name : String(value("agent") ?? "Unknown agent"),
        project: String(value("project") ?? ""),
        machine,
        date: typeof date === "string" ? date.slice(0, 10) : "Date unknown",
      },
    ];
  });
});
</script>

<div class="chats">
  {#each chats as chat (chat.key)}
    <a href={chat.href}><div><strong>{chat.title}</strong><span>{chat.agent} · {chat.machine}{chat.project ? ` · ${chat.project}` : ""}</span></div><div class="date"><span>{chat.date}</span><Icon icon={ArrowUpRightIcon} size={16} /></div></a>
  {:else}<p>No matching conversations in this selection.</p>{/each}
</div>

<style>
  .chats { display: grid; }
  a { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 16px 0; border-bottom: var(--border-divider); text-decoration: none; }
  a:hover strong { color: var(--accent); }
  a > div { min-width: 0; }
  strong { display: block; font-size: 14px; color: var(--text-strong); font-weight: var(--weight-label); overflow-wrap: anywhere; }
  span, p { display: block; font-size: 12px; color: var(--text-muted); overflow-wrap: anywhere; margin-top: 5px; }
  .date { display: flex; align-items: center; gap: 12px; flex-shrink: 0; color: var(--text-muted); }
  @media (max-width: 600px) { a { align-items: flex-start; } .date { flex-direction: column; gap: 4px; align-items: flex-end; } }
</style>
