<script lang="ts">
import ArrowBendDownRightIcon from "phosphor-svelte/lib/ArrowBendDownRightIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import GitBranchIcon from "phosphor-svelte/lib/GitBranchIcon";
import RepeatIcon from "phosphor-svelte/lib/RepeatIcon";
import { untrack } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import { plainTitle } from "../lib/markdown";
import { traceHref } from "../lib/route.svelte";
import { spawnedBy } from "../lib/subagents";
import {
  durationLabel,
  failed,
  placeCall,
  runtimeLabel,
  type TraceTurn,
  turnWindow,
} from "../lib/trace";
import type { CallRow } from "../lib/traceQueries";
import type { ChatSummary } from "../lib/types";

// One turn of a trace: a bar for how long it lasted against the chat's
// longest turn, then its tool calls on the turn's own clock. A call with a
// measured runtime is a solid bar. One whose time Mash estimated from message
// times is a hatched bar and says "up to … est.": an upper bound, never added
// to what was measured. One with neither is a mark where it started, or
// nothing at all, and always says "unknown". Names and prompts are archived
// text and are only ever drawn as text.
let {
  turn,
  longestMs,
  subagents,
  messageHref,
}: {
  turn: TraceTurn;
  /** The chat's longest turn, which this turn's bar is drawn against. */
  longestMs: number;
  /** The subagent chats this chat started. */
  subagents: readonly ChatSummary[];
  messageHref: (messageId: string) => string;
} = $props();

// A long chat holds thousands of calls: a folded turn or loop draws its rows
// only once it is opened.
let shown = $state(untrack(() => turn.rows.length <= 12));
const opened = $state<Record<string, boolean>>({});
const window = $derived(turnWindow(turn));
const width = $derived(
  turn.durationMs !== undefined && longestMs > 0
    ? Math.max(0.6, (turn.durationMs / longestMs) * 100)
    : undefined,
);
const toolShare = $derived(
  turn.durationMs ? Math.min(100, (turn.toolMs / turn.durationMs) * 100) : 0,
);
const estimatedShare = $derived(
  turn.durationMs ? Math.min(100 - toolShare, (turn.estimatedMs / turn.durationMs) * 100) : 0,
);
const calls = (count: number): string =>
  `${count.toLocaleString()} tool call${count === 1 ? "" : "s"}`;
const ESTIMATE =
  "Estimated from the times of the call’s message and its result’s message. The tool ran for this long at most.";
</script>

{#snippet marks(of: readonly CallRow[])}
  <div class="tr-t" aria-hidden="true">
    {#each of as call (call.id)}
      {@const place = placeCall(call, window)}
      {#if place.kind === "bar"}<span class="tbar" class:est={place.estimated} class:bad={failed(call)} style:left="{place.left}%" style:width="{place.width}%"></span>
      {:else if place.kind === "mark"}<span class="tmark" style:left="{place.left}%"></span>{/if}
    {/each}
  </div>
{/snippet}
{#snippet row(call: CallRow)}
  {@const child = spawnedBy(subagents, call.callId)}
  <li class="tr call" data-testid="trace-call">
    <div class="tr-l">
      <a class="tr-a" href={messageHref(call.messageId)}>{call.name}</a>
      {#if failed(call)}<span class="pill bad">{call.status}</span>{/if}
      {#if child}<a class="tr-sub" href={traceHref(child.id, child.machine)} title="Open this subagent’s trace"><Icon icon={ArrowBendDownRightIcon} size={13} /><span>Subagent: {plainTitle(child.subagent?.label || child.title)}</span></a>{/if}
    </div>
    {@render marks([call])}
    {#if call.durationMs === undefined && call.estimatedMs !== undefined}
      <div class="tr-v est" title={ESTIMATE}>{runtimeLabel([call])}</div>
    {:else}
      <div class="tr-v" class:unk={call.durationMs === undefined}>{runtimeLabel([call])}</div>
    {/if}
  </li>
{/snippet}

<li class="tt" data-testid="trace-turn">
  {#if turn.boundary === "branch"}
    <p class="tt-b"><Icon icon={GitBranchIcon} size={14} /><b>Branch</b>This turn continues from an earlier point in the chat, not from the turn above.</p>
  {/if}
  <div class="tr turn">
    <div class="tr-l">
      {#if turn.messageId}
        <a class="tr-a" href={messageHref(turn.messageId)}><b>Turn {turn.number}</b>{#if turn.preview}<span class="tr-p">{turn.preview}</span>{/if}</a>
      {:else}<b>Tool activity outside any turn</b>{/if}
    </div>
    <div class="tr-t" aria-hidden="true">
      {#if width !== undefined}<span class="tbar whole" style:width="{width}%"><span class="tbar" style:width="{toolShare}%"></span><span class="tbar est" style:left="{toolShare}%" style:width="{estimatedShare}%"></span></span>{/if}
    </div>
    <div class="tr-v" class:unk={turn.durationMs === undefined}>{turn.durationMs === undefined ? "unknown" : durationLabel(turn.durationMs)}</div>
  </div>
  {#if turn.calls.length}
    <details class="tt-c" bind:open={shown}>
      <summary>{calls(turn.calls.length)} · {runtimeLabel(turn.calls)}</summary>
      {#if shown}<ol>
        {#each turn.rows as item (item.kind === "call" ? item.call.id : item.calls[0]?.id)}
          {#if item.kind === "call"}
            {@render row(item.call)}
          {:else}
            {@const sum = runtimeLabel(item.calls)}
            <li class="loop" data-testid="trace-loop">
              <details ontoggle={(event) => (opened[item.calls[0]?.id ?? ""] = event.currentTarget.open)}>
                <summary class="tr">
                  <span class="tr-l"><span class="cv"><Icon icon={CaretRightIcon} size={12} /></span><Icon icon={RepeatIcon} size={14} /><span class="tr-n">{item.name}</span><span class="pill">× {item.calls.length} in a row</span></span>
                  {@render marks(item.calls)}
                  <span class="tr-v sum" class:unk={sum === "unknown"} class:est={sum.startsWith("up to")}>{sum}</span>
                </summary>
                {#if opened[item.calls[0]?.id ?? ""]}<ol>{#each item.calls as call (call.id)}{@render row(call)}{/each}</ol>{/if}
              </details>
            </li>
          {/if}
        {/each}
      </ol>{/if}
    </details>
  {/if}
</li>

<style>
  .tt {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 0;
    border-top: var(--border-divider);
  }
  ol {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .tt-b {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    margin: 0 0 6px;
    padding: 6px 10px;
    border-left: 3px solid var(--linked-line);
    border-radius: var(--radius-1);
    background: var(--surface-muted);
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .tt-b b {
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
  /* A row: what it is, its place in time, how long it took. */
  .tr {
    display: grid;
    grid-template-columns: minmax(0, 17rem) minmax(0, 1fr) 8.5rem;
    align-items: center;
    gap: 4px 14px;
    min-height: 30px;
    padding: 2px 8px;
    border-radius: var(--radius-2);
  }
  .tr.call:hover,
  .tr.turn:hover {
    background: var(--surface-hover);
  }
  .tr-l {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 8px;
    min-width: 0;
    font-size: 13px;
  }
  .tr-a {
    display: inline-flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
    max-width: 100%;
    color: var(--text-strong);
  }
  .tr-a:hover {
    text-decoration: underline;
  }
  .call .tr-a,
  .tr-n {
    font-family: var(--type-mono);
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }
  .tr-a b {
    flex: none;
    font-weight: var(--weight-strong);
  }
  .tr-p {
    overflow: hidden;
    color: var(--text-muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tr-sub {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    max-width: 100%;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .tr-sub > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tr-sub:hover {
    color: var(--text-strong);
    text-decoration: underline;
  }
  .tr-t {
    position: relative;
    height: 12px;
    border-radius: var(--radius-1);
    background: var(--surface-muted);
  }
  .turn .tr-t {
    height: 16px;
    background: none;
  }
  .tbar {
    position: absolute;
    inset-block: 0;
    min-width: 2px;
    border-radius: var(--radius-1);
    background: var(--chart-1);
  }
  .tbar.whole {
    left: 0;
    background: var(--chart-2);
  }
  .tbar.whole > .tbar {
    left: 0;
    min-width: 0;
  }
  .tbar.bad {
    --bar: var(--status-needs-you);
    background: var(--status-needs-you);
  }
  /* An estimate from message times: hatched and outlined, never solid. */
  .tbar.est {
    background: repeating-linear-gradient(
      135deg,
      var(--bar, var(--chart-1)) 0 2px,
      transparent 2px 5px
    );
    box-shadow: inset 0 0 0 1px var(--bar, var(--chart-1));
  }
  .tbar.whole > .tbar.est {
    background-color: var(--surface-raised);
  }
  /* Started at a known time, for an unknown length: a hollow mark, no bar. */
  .tmark {
    position: absolute;
    top: 1px;
    width: 10px;
    height: 10px;
    margin-left: -5px;
    border: 1.5px dashed var(--text-muted);
    border-radius: var(--radius-round);
  }
  .tr-v {
    font: var(--weight-label) 12.5px var(--type-mono);
    color: var(--text-strong);
    text-align: right;
    white-space: nowrap;
  }
  .tr-v.unk {
    font-weight: var(--weight-regular);
    color: var(--text-faint);
  }
  .tr-v.est {
    font-weight: var(--weight-regular);
    color: var(--text-muted);
  }
  /* A loop's total can name measured, estimated and unknown: let it wrap. */
  .tr-v.sum {
    white-space: normal;
  }
  .tt-c > summary {
    padding: 4px 8px;
    font-size: 12.5px;
    color: var(--text-muted);
    cursor: pointer;
  }
  .call > .tr-l,
  .loop summary > .tr-l {
    padding-left: 14px;
  }
  .loop .call > .tr-l {
    padding-left: 28px;
  }
  .loop summary {
    cursor: pointer;
    list-style: none;
  }
  .loop summary::-webkit-details-marker {
    display: none;
  }
  .cv {
    display: inline-flex;
    margin-left: -14px;
    color: var(--text-faint);
    transition: transform 120ms ease-out;
  }
  .loop details[open] .cv {
    transform: rotate(90deg);
  }
  .loop summary:hover {
    background: var(--surface-hover);
  }
  /* A phone stacks the row: what and how long, then its place in time. */
  @media (max-width: 700px) {
    .tr {
      grid-template-columns: minmax(0, 1fr) auto;
    }
    .tr-t {
      grid-row: 2;
      grid-column: 1 / -1;
    }
  }
</style>
