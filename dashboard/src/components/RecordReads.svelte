<script lang="ts">
import HandPointingIcon from "phosphor-svelte/lib/HandPointingIcon";
import Icon from "$lib/components/Icon.svelte";
import { type RecordReads, readsLine } from "../lib/recordReads";

// A memory's read signal on its page: how often agents asked for it, when
// last and which, or since when nobody has, or that the server keeps no
// usage log to tell from.
let { reads }: { reads: RecordReads } = $props();
const day = (instant: number): string =>
  new Date(instant).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
const line = $derived(readsLine(reads, day));
</script>

<p class="reads" class:unknown={line.state === "unknown"} data-reads={line.state}><Icon icon={HandPointingIcon} size={14} /><span>{line.text}</span></p>

<style>
  .reads { display: flex; align-items: flex-start; gap: 7px; margin: 0; color: var(--text-body); font-size: 13px; line-height: 1.5; }
  .reads :global(svg) { flex: none; margin-top: 3px; color: var(--text-muted); }
  .unknown { color: var(--text-muted); }
</style>
