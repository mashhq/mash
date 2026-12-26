<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import type { Snippet } from "svelte";
import { catalogOptions } from "../lib/queries";
import { statusOptions } from "../lib/status";
import { updates } from "../lib/updates.svelte";
import CheckUpdates from "./CheckUpdates.svelte";
import MashyButton from "./MashyButton.svelte";

let { unavailable, children }: { unavailable: boolean; children?: Snippet } = $props();
const client = useQueryClient();
const catalogue = createQuery(() => catalogOptions);
const status = createQuery(() => statusOptions);
const machine = $derived(catalogue.data?.localNode ?? "");
const watching = $derived(status.data?.watching);
const state = $derived.by(() => {
  if (unavailable) return { marker: "needs-you", words: "History unavailable" };
  if (watching === undefined) return undefined;
  return watching
    ? { marker: "working", words: "Watching" }
    : { marker: "quiet", words: "Not watching" };
});
const description = $derived(
  [state?.words, unavailable ? "" : machine].filter(Boolean).join(" · "),
);
</script>

<div class="status">
  <MashyButton />
  {@render children?.()}
  <span class="watcher" role="img" aria-label="Machine watcher" title={description || undefined}>
    <span class="watcher-icon" aria-hidden="true"></span>
    {#if state}<span class="watcher-marker {state.marker}" aria-hidden="true"></span>{/if}
  </span>
  <CheckUpdates compact checking={updates.checking} check={() => updates.check(client)} />
</div>

<style>
  .status { display: contents; }
  .watcher {
    position: relative;
    display: inline-grid;
    place-items: center;
    inline-size: 40px;
    block-size: 40px;
    color: var(--text-muted);
  }
  .watcher-icon {
    inline-size: 20px;
    block-size: 20px;
    background: currentColor;
    mask: url("../assets/ragabond/icons/terminal-window.svg") center / contain no-repeat;
  }
  .watcher-marker {
    position: absolute;
    inset-inline-end: 9px;
    inset-block-end: 11px;
    inline-size: 8px;
    block-size: 8px;
  }
  .needs-you {
    background: var(--status-needs-you);
    clip-path: polygon(50% 0, 100% 50%, 50% 100%, 0 50%);
  }
  .working {
    border-radius: var(--radius-round);
    background: var(--status-working);
  }
  .quiet {
    border-radius: var(--radius-round);
    border: 1.5px solid var(--status-quiet);
  }
</style>
