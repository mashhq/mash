<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { agentInfo } from "../lib/agents";

import { concerns, onChange } from "../lib/live";
import { plainTitle } from "../lib/markdown";
import { catalogOptions, stableRead } from "../lib/queries";
import { chatHref } from "../lib/route.svelte";
import { childrenOf } from "../lib/subagents";
import { buildTrace } from "../lib/trace";
import { parseCalls, parseTurns, traceQueries } from "../lib/traceQueries";
import { readTrace } from "../lib/traceRead";
import AgentMark from "./AgentMark.svelte";
import ChatTrace from "./ChatTrace.svelte";
import ChatViewSwitch from "./ChatViewSwitch.svelte";
import QueryError from "./QueryError.svelte";
import Skeleton from "./Skeleton.svelte";
import SubagentOrigin from "./SubagentOrigin.svelte";

// The trace of one chat, on a page of its own beside its transcript. It
// reads the chat's stored turns and tool calls through the read-only
// analytical route, and nothing else: no message text beyond each turn's
// first words, and never the transcript being read.
let { id, node, messageId }: { id: string; node: string; messageId: string } = $props();
const catalogue = createQuery(() => catalogOptions);
const machine = $derived(node || catalogue.data?.localNode || "");
const all = $derived(catalogue.data?.all ?? []);
const chat = $derived(all.find((entry) => entry.id === id && entry.machine === machine));
const subagents = $derived(chat ? childrenOf(all, chat) : []);
const read = createQuery(() => ({
  ...stableRead,
  enabled: machine !== "",
  queryKey: ["trace", id, machine],
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const queries = traceQueries(id, machine);
    const [turns, calls] = await Promise.all([
      readTrace(queries.turns, signal),
      readTrace(queries.calls, signal),
    ]);
    return {
      trace: buildTrace(parseTurns(turns), parseCalls(calls), calls.truncated),
      truncated: turns.truncated || calls.truncated,
    };
  },
}));
// A trace is figures, not text being read, so it follows the chat as it grows.
$effect(() => {
  const chatId = id;
  const from = machine;
  return onChange((change) => {
    if (concerns(change, chatId, from)) void read.refetch();
  });
});
</script>

<div class="tp">
  <header class="tp-h">
    {#if chat}<SubagentOrigin {chat} {all} />{/if}
    <h1 class="h1">{chat ? plainTitle(chat.title) : `Chat ${id.slice(-8)}`}</h1>
    <p class="mts">
      {#if chat}<span class="mt"><AgentMark agent={chat.agent} size="sm" />{agentInfo(chat.agent).name}</span>{/if}
      <span class="mtx">{machine}</span>
    </p>
    <ChatViewSwitch {id} {node} message={messageId} view="trace" />
  </header>
  <QueryError title="Couldn’t load the chat list" query={catalogue} retryLabel="Retry catalogue" />
  {#if read.isPending && !catalogue.error}<Skeleton rows={5} />{/if}
  <QueryError title="Couldn’t load this chat’s trace" query={read} />
  {#if read.data}
    <ChatTrace trace={read.data.trace} truncated={read.data.truncated} {subagents} messageHref={(message) => chatHref(id, node, message)} />
    <p class="meta tp-f">A turn lasts from its first recorded message to its last message or tool call. A tool call’s runtime is measured where the agent recorded one. Where it did not, Ragabond estimates the time from the message that made the call to the message carrying its result. An estimate is an upper bound, never a measurement: it can include a permission prompt or a wait behind other calls made at once, and estimates that overlap in a turn count once.</p>
  {/if}
</div>

<style>
  .tp {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-width: 0;
  }
  .tp-h {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
  }
  .tp-f {
    max-width: 62ch;
  }
</style>
