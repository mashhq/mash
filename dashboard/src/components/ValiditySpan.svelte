<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import CalendarBlankIcon from "phosphor-svelte/lib/CalendarBlankIcon";
import Icon from "$lib/components/Icon.svelte";
import { homeTimeZoneOptions } from "../lib/homeTimeZone";
import { spanLabel } from "../lib/validity";

// When a memory's statement held: "Since Mar 4" while it does, both ends
// once it was replaced or withdrawn. Days are the home time zone's, so the
// words wait for it; nothing is drawn when Mash cannot tell either end.
let {
  from,
  until,
  now,
  icon = true,
}: {
  from: number | null;
  until: number | null;
  now: number;
  /** A calendar before the words, for a line of other marked facts. */
  icon?: boolean;
} = $props();
const zone = createQuery(() => homeTimeZoneOptions);
// A dashboard that cannot name its zone falls back to the browser's.
const words = $derived(zone.isPending ? null : spanLabel(from, until, now, zone.data));
</script>

{#if words}<span class="vs" title={until === null ? "When this started to hold" : "When this held"}>{#if icon}<Icon icon={CalendarBlankIcon} size={13} />{/if}{words}</span>{/if}

<style>
  .vs {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
</style>
