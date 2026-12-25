<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { agentInfo } from "../lib/agents";
import { context } from "../lib/api";
import { highlightParts } from "../lib/highlight";
import { plainTitle } from "../lib/markdown";
import { saidText } from "../lib/message";
import { stableRead } from "../lib/queries";
import type { Message, SearchHit } from "../lib/types";
import AgentMark from "./AgentMark.svelte";
import Highlight from "./Highlight.svelte";
import SkeletonBar from "./SkeletonBar.svelte";

// Beside the results on a wide screen: the message a result matched, with
// what the reader asked just before it, read around that message the way a
// chat opens at a search result. It reads only; opening the chat is a link.
let { hit, query, href }: { hit: SearchHit; query: string; href: string } = $props();
const around = createQuery(() => ({
  ...stableRead,
  queryKey: ["search-preview", hit.chat.machine, hit.chat.id, hit.messageId],
  enabled: !!hit.messageId,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    context(hit.messageId, hit.chat.machine, signal),
}));
const said = (message: Message) =>
  message.presentation === undefined || message.presentation === "dialogue";
// The matched message and the dialogue immediately before it, when available.
const shown = $derived.by(() => {
  const messages = around.data?.messages ?? [];
  const at = messages.findIndex((message) => message.id === hit.messageId);
  const matched = messages[at];
  if (!matched) return [];
  const preceding = messages.slice(0, at).findLast(said);
  return preceding ? [preceding, matched] : [matched];
});
/** A passage of a long message, starting a little before its first match. */
function passage(text: string, limit: number): string {
  const flat = plainTitle(text).replace(/\s+/g, " ").trim();
  if (flat.length <= limit) return flat;
  let offset = 0;
  for (const part of highlightParts(flat, query)) {
    if (part.hit) break;
    offset += part.text.length;
  }
  const start = offset > limit / 3 ? flat.lastIndexOf(" ", offset - 60) + 1 : 0;
  const end = Math.min(flat.length, start + limit);
  return `${start > 0 ? "…" : ""}${flat.slice(start, end)}${end < flat.length ? "…" : ""}`;
}
</script>

<aside class="pv" aria-label="Preview">
  <div class="pv-h">
    <h2><Highlight text={plainTitle(hit.chat.title)} {query} /></h2>
  </div>
  {#if around.isPending && around.isFetching}
    <div class="pv-sk" role="status" aria-label="Loading the message"><SkeletonBar height={12} width="70%" /><SkeletonBar height={12} width="92%" /><SkeletonBar height={12} width="55%" /></div>
  {:else if around.error || !shown.length}
    <!-- Without the message around it, the passage the search returned stands in. -->
    <p class="pv-message hit"><Highlight text={hit.before} {query} /></p>
  {:else}
    {#each shown as message (message.id)}
      <div class="pv-message" class:hit={message.id === hit.messageId}>
        {#if message.role === "user"}
          <span class="pv-who">You</span>
        {:else}
          <span class="pv-who"><AgentMark agent={hit.chat.agent} size="sm" />{agentInfo(hit.chat.agent).name}</span>
        {/if}
        <p><Highlight text={passage(saidText(message), message.role === "user" ? 360 : 700)} {query} /></p>
      </div>
    {/each}
  {/if}
  <a class="pv-open" {href}>Open at this message</a>
</aside>

<style>
  .pv {
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-height: 100%;
    padding: 20px 24px;
    font: var(--type-body);
    color: var(--text-strong);
  }
  .pv-h {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .pv-who {
    font: var(--type-list);
    color: inherit;
  }
  .pv-h h2 {
    font: var(--type-title);
  }
  .pv-message {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 14px;
    margin: 0;
    color: var(--text-faint);
    overflow-wrap: anywhere;
  }
  .pv-message.hit {
    border-inline-start: 2px solid var(--brand-red);
    background: var(--bg-selected);
    color: var(--text-strong);
  }
  .pv-who {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .pv-message p {
    margin: 0;
  }
  .pv :global(mark) {
    background: transparent;
    box-shadow: none;
    color: inherit;
  }
  .pv-sk {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .pv-open {
    display: inline-flex;
    align-self: flex-start;
    align-items: center;
    min-height: 36px;
    padding-inline: 12px;
    border-radius: var(--radius-5);
    background: var(--bg-selected);
    color: var(--text-body);
    font: var(--type-list);
  }
</style>
