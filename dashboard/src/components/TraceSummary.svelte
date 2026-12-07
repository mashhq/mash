<script lang="ts">
import { type ChatTrace, durationLabel, shareLabel, timeShares } from "../lib/trace";

// Where a chat's time went, in one strip: the span from its first to its
// last timestamp, split into measured tool runtime, the rest of its turns and
// the waits between them. It says how much of the time is accounted for, and
// how many tool calls have no measured runtime at all.
let { trace, truncated = false }: { trace: ChatTrace; truncated?: boolean } = $props();
const totals = $derived(trace.totals);
const shares = $derived(timeShares(totals));
const measured = $derived(totals.calls - totals.unmeasured);
const parts = $derived(
  shares
    ? [
        { key: "tools", label: "Measured tool runtime", ms: shares.tools },
        { key: "rest", label: "Rest of the turns", ms: shares.rest },
        { key: "between", label: "Between turns", ms: shares.between },
      ]
    : [],
);
const plural = (count: number, word: string): string =>
  `${count.toLocaleString()} ${word}${count === 1 ? "" : "s"}`;
</script>

<section class="tsum" aria-label="Where the time went">
  <dl class="tsum-n">
    <div><dt>First to last message</dt><dd>{totals.spanMs === undefined ? "Unknown" : durationLabel(totals.spanMs)}</dd></div>
    <div><dt>Turns</dt><dd>{trace.turns.length.toLocaleString()}</dd></div>
    <div><dt>Tool calls</dt><dd>{totals.calls.toLocaleString()}</dd></div>
    <div><dt>Measured tool runtime</dt><dd>{measured ? durationLabel(totals.toolMs) : totals.calls ? "Unknown" : "None"}</dd></div>
  </dl>
  {#if shares}
    <div class="tsum-bar" role="img" aria-label={parts.map((part) => `${part.label}: ${durationLabel(part.ms)}`).join("; ")}>
      {#each parts as part (part.key)}
        {#if part.ms > 0}<span class="seg {part.key}" style:flex-grow={part.ms}></span>{/if}
      {/each}
    </div>
    <ul class="tsum-key">
      {#each parts as part (part.key)}
        {@const untimed = part.key === "tools" && totals.calls > 0 && !measured}
        <li><span class="sw {part.key}"></span>{part.label}{#if untimed}<span class="mtx">unknown</span>{:else}<b>{durationLabel(part.ms)}</b><span class="mtx">{shareLabel(part.ms / shares.spanMs)}</span>{/if}</li>
      {/each}
    </ul>
    <p class="tsum-a" data-testid="trace-accounted">
      {#if !totals.calls}
        This chat made no tool calls; its {durationLabel(totals.turnMs)} in turns is the model’s.
      {:else if !measured}
        None of its {plural(totals.calls, "tool call")} has a measured runtime, so none of the {durationLabel(totals.turnMs)} in turns is accounted for.
      {:else}
        Measured tool runtime accounts for <b>{shareLabel(shares.accounted)}</b> of the {durationLabel(totals.turnMs)} spent in turns.
        {#if totals.unmeasured}{totals.unmeasured.toLocaleString()} of {plural(totals.calls, "tool call")} {totals.unmeasured === 1 ? "has" : "have"} no measured runtime; {totals.unmeasured === 1 ? "its" : "their"} time is in the rest.{:else}The rest is the model and anything nobody timed.{/if}
      {/if}
    </p>
  {:else}
    <p class="tsum-a" data-testid="trace-accounted">{#if totals.spanMs === 0}This chat starts and ends at the same recorded moment, so there is no time to divide.{:else}This chat’s turns carry no usable timestamps, so no share of its time can be shown.{/if}{#if measured} Its measured tool runtime adds up to {durationLabel(totals.toolMs)}.{/if}</p>
  {/if}
  {#if truncated}<p class="tsum-a" role="status">This chat is longer than a trace reads at once: only its first {plural(trace.turns.length, "turn")} and {plural(totals.calls, "tool call")} are shown, and the figures above cover only those.</p>{/if}
</section>

<style>
  .tsum {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 18px 20px;
    border: var(--border-outline);
    border-radius: var(--radius-box);
    background: var(--surface-raised);
  }
  .tsum-n {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(132px, 1fr));
    gap: 12px 20px;
    margin: 0;
  }
  dt {
    font-size: 12px;
    color: var(--text-muted);
  }
  dd {
    margin: 2px 0 0;
    font: var(--weight-strong) 20px / 1.2 var(--type-mono);
    color: var(--text-strong);
  }
  .tsum-bar {
    display: flex;
    gap: 2px;
    height: 14px;
  }
  .seg {
    flex: 1 1 0;
    min-width: 3px;
    border-radius: var(--radius-1);
  }
  .tools {
    background: var(--chart-1);
  }
  .rest {
    background: var(--chart-2);
  }
  .between {
    background: var(--surface-muted);
    box-shadow: inset 0 0 0 1px var(--line-strong);
  }
  .tsum-key {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 18px;
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 12.5px;
    color: var(--text-muted);
  }
  .tsum-key li {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .tsum-key b {
    font: var(--weight-label) 12.5px var(--type-mono);
    color: var(--text-strong);
  }
  .sw {
    width: 10px;
    height: 10px;
    border-radius: var(--radius-1);
  }
  .tsum-a {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--text-body);
  }
  .tsum-a b {
    font-weight: var(--weight-strong);
    color: var(--text-strong);
  }
</style>
