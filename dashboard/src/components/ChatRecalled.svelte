<script lang="ts">
// Beside a chat: the memories its agent was given at the start by Ragabond's
// plugin or asked Ragabond for during it, as the service's usage log tells. It
// answers "what did the agent know here?". Each is its topic tile, its
// statement and how it reached the chat, linked to the memory. The log
// holds reads only since it began, so the list says since when when that
// is after the chat started. With nothing recalled, or no log, it shows
// nothing at all.
import HandPointingIcon from "phosphor-svelte/lib/HandPointingIcon";
import Icon from "$lib/components/Icon.svelte";
import { recalledLine, recalledSince } from "../lib/recordReads";
import type { NativeRecord } from "../lib/records";
import { recordHref } from "../lib/route.svelte";
import { kindFallback, kindTint } from "../lib/topicIcons";
import TopicTile from "./TopicTile.svelte";

let {
  records,
  started,
  back,
}: {
  /** The chat's recalled memories, each with that chat's `reads`. */
  records: readonly NativeRecord[];
  /** When the chat started, when known. */
  started: number | undefined;
  /** Where a memory's page leads back to: this chat. */
  back: string;
} = $props();
const since = $derived(
  records.reduce<number | null>((oldest, record) => {
    const at = record.reads ? recalledSince(record.reads, started) : null;
    return at === null ? oldest : Math.min(oldest ?? at, at);
  }, null),
);
const day = (instant: number): string =>
  new Date(instant).toLocaleDateString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
</script>

{#if records.length}
<div class="recalled">
  <h2 class="cs-h"><span><Icon icon={HandPointingIcon} size={14} />Recalled in this chat</span></h2>
  <ul>
    {#each records as record (record.node + record.id)}
      {@const revision = record.revisions.find((revision) => revision.revision === record.currentRevision)}
      {#if revision}
        <li><a href={recordHref(record.id, record.node, back)}><TopicTile icon={record.icon} fallback={kindFallback[revision.details.kind] ?? "pencil-simple"} tint={kindTint(revision.details.kind)} dim={record.validUntil !== null} compact /><span><b class="clamp">{revision.statement}</b>{#if record.reads}<small>{recalledLine(record.reads)}</small>{/if}</span></a></li>
      {/if}
    {/each}
  </ul>
  {#if since !== null}<p class="since">Since {day(since)}, the oldest read Ragabond's usage log holds.</p>{/if}
</div>
{/if}

<style>
  .recalled { display: flex; flex-direction: column; gap: 6px; }
  .cs-h { display: flex; align-items: center; min-height: 32px; margin-top: 14px; padding: 6px 8px 4px; font-size: 12px; font-weight: var(--weight-label); color: var(--text-faint); }
  .cs-h > span { display: inline-flex; align-items: center; gap: 7px; }
  ul { display: flex; flex-direction: column; gap: 2px; margin: 0; padding: 0; list-style: none; }
  a { display: flex; align-items: flex-start; gap: 10px; padding: 8px 10px; border-radius: var(--radius-6); color: var(--text-strong); }
  a:hover { background: var(--surface-hover); color: var(--text-strong); }
  a > span { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
  b { font-size: 12.5px; font-weight: var(--weight-regular); line-height: 1.45; }
  small { font-size: 11.5px; color: var(--text-faint); }
  .since { margin: 0; padding: 0 8px; font-size: 11.5px; line-height: 1.45; color: var(--text-faint); }
</style>
