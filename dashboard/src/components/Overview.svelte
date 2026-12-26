<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { agentInfo, agents } from "../lib/agents";
import { whenLabel } from "../lib/browse";
import { chatMenu } from "../lib/chatMenu";
import { contextMenu } from "../lib/contextMenu.svelte";
import { plainTitle } from "../lib/markdown";
import { onThisMachine } from "../lib/openIn";
import { stableRead } from "../lib/queries";
import { scopedRecordPage } from "../lib/records";
import { chatHref } from "../lib/route.svelte";
import { scopeText } from "../lib/scope.svelte";
import { createScoped } from "../lib/scoped.svelte";
import type { ChatSummary, NativeAgent } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import MachineFilter from "./MachineFilter.svelte";
import OverviewResume from "./OverviewResume.svelte";
import QueryError from "./QueryError.svelte";

const catalogue = createScoped();
const chats = $derived(catalogue.data?.chats ?? []);
const local = $derived(catalogue.data?.localNode);
const waiting = createQuery(() => {
  const reading = catalogue.data?.scope;
  return {
    ...stableRead,
    queryKey: ["records", "overview:review=candidate", reading && scopeText(reading)],
    enabled: reading !== undefined,
    queryFn: ({ signal }: { signal: AbortSignal }) => {
      if (!reading) throw new Error("The viewing scope is not known yet.");
      return scopedRecordPage("review=candidate", reading, signal);
    },
  };
});
const needsReview = $derived(
  new Set(
    (waiting.data?.page.records ?? []).flatMap((record) => {
      const current = record.revisions.find(
        (revision) => revision.revision === record.currentRevision,
      );
      return current?.review === "candidate" ? current.evidence.map((source) => source.chatId) : [];
    }),
  ),
);
const statuses = ["Needs you", "Working", "Quiet"] as const;
const markers = { "Needs you": "needs-you", Working: "working", Quiet: "quiet" } as const;
function status(chat: ChatSummary): (typeof statuses)[number] {
  if (needsReview.has(chat.id)) return "Needs you";
  return chat.subagent?.finished === false ? "Working" : "Quiet";
}
const groups = $derived(
  statuses.map((label) => ({
    label,
    rows: chats.filter((chat) => status(chat) === label),
  })),
);
const nativeAgents = Object.keys(agents) as NativeAgent[];
const now = Date.now();
const key = (chat: ChatSummary) => JSON.stringify([chat.machine, chat.id]);
let selected = $state("");
const current = $derived(
  chats.find((chat) => key(chat) === selected) ??
    groups.find((group) => group.rows.length)?.rows[0],
);
function menu(event: MouseEvent, chat: ChatSummary): void {
  contextMenu.show(
    event,
    chatMenu(chat, chatHref(chat.id, chat.machine), onThisMachine(chat, local)),
  );
}
</script>

<div class="home-bands">
  <section class="home-context" aria-labelledby="home-title">
    <header>
      <h1 id="home-title">Home</h1>
      <div class="agent-status">
        {#each nativeAgents as agent (agent)}
          {@const state = statuses.find((label) => groups.find((group) => group.label === label)?.rows.some((chat) => chat.agent === agent))}
          <span class="agent-state" role="img" aria-label={state ? agentInfo(agent).name + " · " + state : agentInfo(agent).name}>
            <AgentMark {agent} size="sm" />
            {#if state}<span class="state-marker {markers[state]}" aria-hidden="true"></span>{/if}
          </span>
        {/each}
      </div>
    </header>
    {#if !catalogue.error}<MachineFilter place="bar" />{/if}
    <QueryError title="Couldn’t load chats" query={catalogue} />
    <div aria-label="Chats">
      {#each groups as group (group.label)}
        <section class="home-group">
          <h2>{group.label}</h2>
          {#each group.rows as chat (key(chat))}
            <button type="button" class="home-row" aria-pressed={current === chat} onclick={() => (selected = key(chat))} oncontextmenu={(event) => menu(event, chat)}>
              <AgentMark agent={chat.agent} size="sm" />
              <span class="row-title">{plainTitle(chat.title)}</span>
              {#if chat.updatedMs !== undefined}<time>{whenLabel(chat.updatedMs, now)}</time>{/if}
            </button>
          {/each}
        </section>
      {/each}
    </div>
    {#each catalogue.data?.warnings ?? [] as warning (warning)}<p class="meta" role="status">{warning}</p>{/each}
  </section>
  <div class="home-detail">
    {#if current}
      <OverviewResume chat={current} local={onThisMachine(current, local)} />
    {:else if catalogue.data && !catalogue.isFetching}
      <p class="home-empty">No indexed chats yet. <a class="a" href="https://ragabond.ai/synchronization/#refresh-now">Update your chat history</a>.</p>
    {/if}
  </div>
</div>

<style>
  :global(#app #main:has(> .home-bands)) { max-width: none; padding-block-start: 0; padding-inline: 0; gap: 0; }
  .home-bands { display: flex; flex: 1; min-height: 100dvh; }
  .home-context { width: var(--band-context); flex: 0 0 var(--band-context); min-width: 0; padding: var(--space-24) var(--space-16); border-inline-end: 1px solid var(--graph-divider); }
  .home-detail { flex: 1; min-width: 0; }
  .home-empty { padding: var(--space-48) var(--space-64); font: var(--type-body); }
  header { display: flex; align-items: center; justify-content: space-between; gap: var(--space-8); }
  h1 { font: var(--type-title); }
  h2 { font: var(--type-group); color: var(--text-faint); margin: var(--space-16) var(--space-4) var(--space-4); }
  .agent-status { display: flex; gap: var(--space-8); }
  .agent-state { display: inline-flex; position: relative; }
  .agent-state :global(.mark.sm) { width: 14px; height: 14px; }
  .state-marker { position: absolute; width: 10px; height: 10px; inset: auto -3px -3px auto; }
  .needs-you { background: var(--status-needs-you); clip-path: polygon(50% 0, 100% 50%, 50% 100%, 0 50%); }
  .working { background: var(--status-working); border-radius: var(--radius-full); }
  .quiet { border: 1.5px solid var(--status-quiet); border-radius: var(--radius-full); }
  .home-row { position: relative; display: flex; align-items: center; width: 100%; height: 36px; gap: var(--space-8); padding-inline: var(--space-8); border-radius: var(--radius-control); color: var(--text-body); font: var(--type-list); }
  .home-row[aria-pressed="true"], .home-row:hover { background: var(--bg-selected); color: var(--text-strong); }
  .home-row[aria-pressed="true"]::before { content: ""; position: absolute; inset: var(--space-8) auto auto 0; width: 2px; height: 20px; background: var(--brand-red); }
  .home-row :global(.mark.sm) { width: 20px; height: 20px; flex: 0 0 20px; }
  .row-title { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; text-align: start; }
  time { flex: none; color: var(--text-faint); font: var(--type-list-sm); }
</style>
