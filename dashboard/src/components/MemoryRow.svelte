<script lang="ts">
import { whenLabel } from "../lib/browse";
import { type NativeRecord, standing } from "../lib/records";
import { recordHref } from "../lib/route.svelte";
import { standingTone } from "../lib/tone";
import { kindFallback, kindTint } from "../lib/topicIcons";
import KindPill from "./KindPill.svelte";
import StatusBadge from "./StatusBadge.svelte";
import TopicTile from "./TopicTile.svelte";
import ValiditySpan from "./ValiditySpan.svelte";

// One memory in a card list: its topic icon, what it says, then its kind and standing as
// pills, when it held once it no longer does, and when it was saved.
let { record, back = "#/records" }: { record: NativeRecord; back?: string } = $props();
const revision = $derived(
  record.revisions.find((revision) => revision.revision === record.currentRevision) ??
    record.revisions[0],
);
</script>

{#if revision}
  {@const settled = standing(revision)}
  <a class="chatrow mrow" href={recordHref(record.id, record.node, back)}>
    <TopicTile icon={record.icon} fallback={kindFallback[revision.details.kind] ?? "pencil-simple"} tint={kindTint(revision.details.kind)} dim={record.validUntil !== null} compact />
    <span class="clamp clamp3">{revision.statement}</span>
    <span class="pills">
      <KindPill kind={revision.details.kind} lower />
      {#if settled !== "established"}<StatusBadge pill tone={standingTone(settled)} words={settled} size={12} />{/if}
      {#if record.validUntil !== null}<span class="mtx"><ValiditySpan from={record.validFrom} until={record.validUntil} now={Date.now()} icon={false} /></span>{/if}
      <span class="mtx">{whenLabel(revision.recordedAt, Date.now())}</span>
    </span>
  </a>
{/if}

<style>
  /* The tile leads the row; the statement and the pills stack beside it. */
  .mrow {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    column-gap: 12px;
  }
  .mrow > :global(.tt) {
    grid-row: 1 / span 2;
    align-self: start;
  }
</style>
