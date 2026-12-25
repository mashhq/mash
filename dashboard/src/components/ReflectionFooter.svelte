<script lang="ts">
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ThumbsDownIcon from "phosphor-svelte/lib/ThumbsDownIcon";
import ThumbsUpIcon from "phosphor-svelte/lib/ThumbsUpIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentInfo, agents } from "../lib/agents";
import { isAgent } from "../lib/api";
import type { ReflectionWriteup } from "../lib/reflection";

// What the reflection was made from and by whom, a way to read it again, and
// whether it helped. That answer stays in this browser: nothing is sent.
let {
  read,
  writeup,
  storageKey,
  timeZone,
  refreshing = false,
  onrefresh,
}: {
  /** What was read; null without the runtime, which is what counts chats. */
  read: {
    readonly chats: number;
    readonly agents: readonly string[];
    readonly machines: readonly string[];
  } | null;
  writeup: ReflectionWriteup | null;
  /** Where this period's answer to "Helpful?" is kept. */
  storageKey: string;
  /** The home time zone the writing time is told in. */
  timeZone: string;
  refreshing?: boolean;
  onrefresh: () => void;
} = $props();
function stored(key: string): "yes" | "no" | null {
  try {
    const value = globalThis.localStorage?.getItem(key);
    return value === "yes" || value === "no" ? value : null;
  } catch {
    return null;
  }
}
let helpful = $state<"yes" | "no" | null>(null);
$effect(() => {
  helpful = stored(storageKey);
});
function answer(value: "yes" | "no"): void {
  helpful = value;
  try {
    globalThis.localStorage?.setItem(storageKey, value);
  } catch {
    // The answer still shows for this visit.
  }
}
const plural = (count: number, word: string): string => `${count} ${word}${count === 1 ? "" : "s"}`;
const writer = $derived.by(() => {
  if (!writeup) return "";
  const by = writeup.generated_by;
  if (by.via === "mashy") return by.model ? `Bondito (${by.model})` : "Bondito";
  return by.agent && isAgent(by.agent) ? agentInfo(by.agent).name : (by.agent ?? "your agent");
});
const when = $derived(
  writeup
    ? new Date(writeup.generated_at).toLocaleString(undefined, {
        dateStyle: "medium",
        timeStyle: "short",
        timeZone,
      })
    : "",
);
</script>

<footer class="card foot" aria-label="About this reflection">
  <div class="about">
    {#if read}<p>Read {plural(read.chats, "chat")} from {plural(read.agents.length, "agent")} on {plural(read.machines.length, "machine")}.</p>{/if}
    {#if writeup}<p>Written by {writer} on {when}, from your Ragabond history.</p>
    {:else}<p>Counted by Ragabond from your history. Nothing written yet.</p>{/if}
  </div>
  <div class="controls">
    <button class="btn sm" type="button" disabled={refreshing} onclick={onrefresh}><Icon icon={ArrowClockwiseIcon} size={14} />{refreshing ? "Refreshing…" : "Refresh"}</button>
    {#if writeup}
      <div class="helpful" role="group" aria-label="Was this helpful?">
        <span>Helpful?</span>
        <button class="btn sm" type="button" aria-pressed={helpful === "yes"} onclick={() => answer("yes")}><Icon icon={ThumbsUpIcon} size={14} state={helpful === "yes" ? "on" : "rest"} />Yes</button>
        <button class="btn sm" type="button" aria-pressed={helpful === "no"} onclick={() => answer("no")}><Icon icon={ThumbsDownIcon} size={14} state={helpful === "no" ? "on" : "rest"} />No</button>
      </div>
    {/if}
  </div>
  {#if helpful}<p class="thanks" role="status">Thanks. Kept in this browser only.</p>{/if}
</footer>

<style>
  .foot { display: grid; gap: 12px; }
  p { margin: 0; color: var(--text-muted); font-size: 13px; line-height: 1.55; }
  .about { display: grid; gap: 2px; }
  .controls { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px; }
  .helpful { display: flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-muted); }
  .helpful [aria-pressed="true"] { border-color: var(--selected-ring); background: var(--selected-surface); color: var(--text-strong); }
  .thanks { font-size: 12px; color: var(--text-faint); }
</style>
