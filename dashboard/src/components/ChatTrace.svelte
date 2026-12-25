<script lang="ts">
import GitForkIcon from "phosphor-svelte/lib/GitForkIcon";
import Icon from "$lib/components/Icon.svelte";
import { plainTitle } from "../lib/markdown";
import { traceHref } from "../lib/route.svelte";
import type { ChatTrace } from "../lib/trace";
import type { ChatSummary } from "../lib/types";
import EmptyState from "./EmptyState.svelte";
import TraceSummary from "./TraceSummary.svelte";
import TraceTurn from "./TraceTurn.svelte";

// A chat's trace: where its time went, then every turn in order with the
// tool calls inside it: solid bars for measured runtimes, hatched ones for
// estimates from message times. Following a turn or a call opens the transcript at
// that message. A subagent started by a tool call is linked from that call;
// one with no recorded starting call is listed after the turns.
let {
  trace,
  truncated = false,
  subagents = [],
  messageHref,
}: {
  trace: ChatTrace;
  /** The chat held more turns or calls than one trace reads. */
  truncated?: boolean;
  /** The subagent chats this chat started. */
  subagents?: readonly ChatSummary[];
  messageHref: (messageId: string) => string;
} = $props();
const linked = $derived(
  new Set(trace.turns.flatMap((turn) => turn.calls.flatMap((call) => call.callId ?? []))),
);
const unplaced = $derived(
  subagents.filter((chat) => !chat.subagent?.spawnCallId || !linked.has(chat.subagent.spawnCallId)),
);
</script>

{#if !trace.turns.length}
  <EmptyState card title="Nothing to trace yet">Ragabond has no turns or tool calls stored for this chat. A chat that was just indexed, or holds only context, has none.</EmptyState>
{:else}
  <div class="ct-w">
  <TraceSummary {trace} {truncated} />
  <section class="ct" aria-label="Turns">
    <div class="ct-h" aria-hidden="true"><span>Turn and tool calls</span><span>Time</span><span>Duration</span></div>
    <ol class="ct-l">
      {#each trace.turns as turn (turn.id)}
        <TraceTurn {turn} longestMs={trace.longestMs} {subagents} {messageHref} />
      {/each}
    </ol>
    <p class="ct-k">
      <span><i class="sw whole"></i>turn, against the longest turn</span>
      <span><i class="sw"></i>measured tool runtime</span>
      <span><i class="sw est"></i>estimate from message times, an upper bound</span>
      <span><i class="sw mark"></i>tool call with no measured or estimated runtime</span>
    </p>
  </section>
  {#if unplaced.length}
    <section class="ct-s" aria-label="Subagent chats">
      <h2 class="h2"><Icon icon={GitForkIcon} size={15} />Subagents with no recorded starting call</h2>
      <ul>
        {#each unplaced as chat (chat.id)}
          <li><a href={traceHref(chat.id, chat.machine)}>{plainTitle(chat.subagent?.label || chat.title)}</a>{#if chat.subagent?.role}<span class="mtx">{chat.subagent.role}</span>{/if}</li>
        {/each}
      </ul>
    </section>
  {/if}
  </div>
{/if}

<style>
  .ct-w {
    display: flex;
    flex-direction: column;
    gap: 18px;
    min-width: 0;
  }
  .ct {
    display: flex;
    flex-direction: column;
  }
  .ct-h {
    display: grid;
    grid-template-columns: minmax(0, 17rem) minmax(0, 1fr) 8.5rem;
    gap: 14px;
    padding: 0 8px 6px;
    font-size: 11.5px;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-faint);
  }
  .ct-h > :last-child {
    text-align: right;
  }
  .ct-l {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    list-style: none;
    border-bottom: var(--border-divider);
  }
  .ct-k {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    margin: 10px 8px 0;
    font-size: 12px;
    color: var(--text-muted);
  }
  .ct-k span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sw {
    width: 14px;
    height: 10px;
    border-radius: var(--radius-1);
    background: var(--chart-1);
  }
  .sw.whole {
    background: var(--chart-2);
  }
  .sw.est {
    background: repeating-linear-gradient(135deg, var(--chart-1) 0 2px, transparent 2px 5px);
    box-shadow: inset 0 0 0 1px var(--chart-1);
  }
  .sw.mark {
    width: 10px;
    border: 1.5px dashed var(--text-muted);
    border-radius: var(--radius-round);
    background: none;
  }
  .ct-s ul {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 8px 0 0;
    padding: 0;
    list-style: none;
    font-size: 13.5px;
  }
  .ct-s li {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    align-items: baseline;
  }
  .ct-s a:hover {
    text-decoration: underline;
  }
  @media (max-width: 700px) {
    .ct-h {
      display: none;
    }
  }
</style>
