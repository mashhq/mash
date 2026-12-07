<script lang="ts">
import { type ChatTrace, durationLabel, shareLabel, timeShares } from "../lib/trace";

// Where a chat's time went, in one strip: the span from its first to its
// last timestamp, split into measured tool runtime, tool time estimated from
// message times, the rest of its turns and the waits between them. Measured
// and estimated stay apart in every figure: an estimate is an upper bound. It
// says what share of the time each accounts for, and how many tool calls have
// neither.
let { trace, truncated = false }: { trace: ChatTrace; truncated?: boolean } = $props();
const totals = $derived(trace.totals);
const shares = $derived(timeShares(totals));
const measured = $derived(totals.calls - totals.estimated - totals.unknown);
const parts = $derived(
  shares
    ? [
        { key: "tools", label: "Measured tool runtime", ms: shares.tools },
        ...(totals.estimated
          ? [{ key: "est", label: "Estimated tool time, at most", ms: shares.estimated }]
          : []),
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
    {#if totals.estimated}<div><dt>Estimated tool time</dt><dd>up to {durationLabel(totals.estimatedMs)}</dd></div>{/if}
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
      {:else if totals.estimated}
        {#if measured}
          Of the {durationLabel(totals.turnMs)} spent in turns, measured tool runtime accounts for <b>{shareLabel(shares.accounted)}</b> and tool time estimated from message times for up to <b>{shareLabel(shares.estimatedShare)}</b>.
        {:else}
          None of its {plural(totals.calls, "tool call")} has a measured runtime. Tool time estimated from message times accounts for up to <b>{shareLabel(shares.estimatedShare)}</b> of the {durationLabel(totals.turnMs)} spent in turns.
        {/if}
        {#if totals.unknown}{totals.unknown.toLocaleString()} of {plural(totals.calls, "tool call")} {totals.unknown === 1 ? "has" : "have"} neither; {totals.unknown === 1 ? "its" : "their"} time is in the rest.{:else}The rest is the model.{/if}
        An estimate is an upper bound: it can include a permission prompt or a wait behind other calls.
      {:else if !measured}
        None of its {plural(totals.calls, "tool call")} has a measured runtime, so none of the {durationLabel(totals.turnMs)} in turns is accounted for.
      {:else}
        Measured tool runtime accounts for <b>{shareLabel(shares.accounted)}</b> of the {durationLabel(totals.turnMs)} spent in turns.
        {#if totals.unknown}{totals.unknown.toLocaleString()} of {plural(totals.calls, "tool call")} {totals.unknown === 1 ? "has" : "have"} no measured runtime; {totals.unknown === 1 ? "its" : "their"} time is in the rest.{:else}The rest is the model and anything nobody timed.{/if}
      {/if}
    </p>
  {:else}
    <p class="tsum-a" data-testid="trace-accounted">{#if totals.spanMs === 0}This chat starts and ends at the same recorded moment, so there is no time to divide.{:else}This chat’s turns carry no usable timestamps, so no share of its time can be shown.{/if}{#if measured} Its measured tool runtime adds up to {durationLabel(totals.toolMs)}.{/if}{#if totals.estimated} Its tool time estimated from message times adds up to {durationLabel(totals.estimatedMs)} at most.{/if}</p>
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
  /* An estimate from message times: hatched and outlined, never solid. */
  .est {
    background: repeating-linear-gradient(135deg, var(--chart-1) 0 2px, transparent 2px 5px);
    box-shadow: inset 0 0 0 1px var(--chart-1);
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
