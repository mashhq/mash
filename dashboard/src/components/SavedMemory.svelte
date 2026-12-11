<script lang="ts">
import BrainIcon from "phosphor-svelte/lib/BrainIcon";
import Icon from "$lib/components/Icon.svelte";
import { kindWithArticle, type NativeRecord } from "../lib/records";
import { recordHref, recordsHref } from "../lib/route.svelte";

// Under a message: each memory saved from it, as a raised card in a butter
// ring with its statement and the way to it on the memory page.
let {
  records,
  messageId,
  memoryParams,
}: { records: readonly NativeRecord[]; messageId: string; memoryParams: URLSearchParams } =
  $props();
</script>

{#each records as record (record.id)}
  {@const revision = record.revisions.find((revision) => revision.revision === record.currentRevision)}
  {#if revision?.evidence.some((source) => source.messageId === messageId)}
    <a class="tv-mem" href={recordHref(record.id, record.node, recordsHref(memoryParams))}>
      <span class="tv-mem-i" aria-hidden="true"><Icon icon={BrainIcon} size={14} /></span>
      <span class="tv-mem-t"><b>{revision.statement}</b><small>Saved as {kindWithArticle(revision.details.kind)} from this message</small></span>
      <span class="tv-mem-o">Open in Memory</span>
    </a>
  {/if}
{/each}
