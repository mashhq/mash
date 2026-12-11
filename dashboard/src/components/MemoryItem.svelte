<script lang="ts">
import CircleDashedIcon from "phosphor-svelte/lib/CircleDashedIcon";
import ClockIcon from "phosphor-svelte/lib/ClockIcon";
import FileDashedIcon from "phosphor-svelte/lib/FileDashedIcon";
import GitDiffIcon from "phosphor-svelte/lib/GitDiffIcon";
import Icon from "$lib/components/Icon.svelte";
import { agentNamed } from "../lib/agents";
import { whenLabel } from "../lib/browse";
import { currentOf } from "../lib/memoryView";
import { kindIcons } from "../lib/recordIcons";
import {
  label,
  type NativeRecord,
  scopeLabel,
  scopeName,
  standing,
  statePill,
  timingLabel,
} from "../lib/records";
import { recordHref } from "../lib/route.svelte";
import { lifecycleTone, recency, standingTone } from "../lib/tone";
import { kindFallback, kindTint } from "../lib/topicIcons";
import AgentMark from "./AgentMark.svelte";
import MachineIcon from "./MachineIcon.svelte";
import StatusBadge from "./StatusBadge.svelte";
import TopicTile from "./TopicTile.svelte";

// One memory in the memory page's list: its topic icon on a tile tinted by
// its kind, the statement,
// then its kind, who saved it, what it applies to and the machine, with the
// time at the end. Anything that should give the reader pause (not yet
// confirmed, quotes changed, a conflict, replaced) is a pill under that.
// Pointing at a row or reaching it by keyboard shows it in the preview.
let {
  record,
  back,
  machine,
  now,
  selected = false,
  preview,
}: {
  record: NativeRecord;
  back: string;
  /** The machine to name when the record carries none: this one. */
  machine: string;
  now: number;
  selected?: boolean;
  preview?: () => void;
} = $props();
const revision = $derived(currentOf(record));
</script>

{#if revision}
  {@const Glyph = kindIcons[revision.details.kind]}
  {@const settled = standing(revision)}
  {@const recorder = agentNamed(revision.recordedBy)}
  {@const timing = timingLabel(revision, now)}
  {@const where = record.node || machine}
  {@const ended = statePill(revision.details.state) !== "ok"}
  <article class="mi" class:on={selected} aria-current={selected ? "true" : undefined}>
    <span class="lead"><TopicTile icon={record.icon} fallback={kindFallback[revision.details.kind] ?? "pencil-simple"} tint={kindTint(revision.details.kind)} dim={ended} /></span>
    <span class="body">
      <span class="top"><span class="kindp kind-{revision.details.kind}"><Icon icon={Glyph} size={12} />{label(revision.details.kind).toLowerCase()}</span><span class="when {recency(revision.recordedAt, now)}">{whenLabel(revision.recordedAt, now)}</span></span>
      <a href={recordHref(record.id, record.node, back)} onpointerenter={preview} onfocus={preview}>{revision.statement}</a>
      <span class="meta-l">
        <span class="mi-kind ink-{revision.details.kind}">{label(revision.details.kind)}</span>
        <span class="sep" aria-hidden="true">·</span>
        {#if revision.recordedBy}<span class="mi-who">{#if recorder}<AgentMark agent={recorder} size="sm" />{/if}{revision.recordedBy}</span><span class="sep" aria-hidden="true">·</span>{/if}
        <span title={scopeLabel(record.scope)}>{scopeName(record.scope)}</span>
        {#if where}<span class="sep" aria-hidden="true">·</span><span class="mi-who"><MachineIcon machine={where} size={12} />{where}</span>{/if}
      </span>
      {#if ended || settled !== "established" || !revision.evidenceCurrent || record.conflicted || timing}
        <span class="pills">
          {#if ended}<StatusBadge pill tone={lifecycleTone(revision.details.state)} words={label(revision.details.state).toLowerCase()} size={12} />{/if}
          {#if settled !== "established"}<span class="pill st tone-{standingTone(settled)}"><Icon icon={CircleDashedIcon} size={12} />{settled}</span>{/if}
          {#if !revision.evidenceCurrent}<span class="pill bad"><Icon icon={FileDashedIcon} size={12} />stale evidence</span>{/if}
          {#if record.conflicted}<span class="pill bad"><Icon icon={GitDiffIcon} size={12} />conflicting records</span>{/if}
          {#if timing}<span class="pill warn"><Icon icon={ClockIcon} size={12} />{timing.toLowerCase()}</span>{/if}
        </span>
      {/if}
    </span>
    <span class="when side {recency(revision.recordedAt, now)}">{whenLabel(revision.recordedAt, now)}</span>
  </article>
{/if}

<style>
  .mi {
    position: relative;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    padding: 11px 12px;
    border-radius: var(--radius-6);
    color: var(--text-strong);
  }
  .mi:hover,
  .mi.on {
    background: var(--selected-surface);
  }
  .mi:has(a:focus-visible) {
    outline: 2px solid var(--focus);
    outline-offset: -2px;
  }
  .lead {
    display: flex;
    align-self: start;
  }
  /* Each kind keeps its tint on the phone's kind pill. */
  .kindp.kind-decision {
    background: var(--kind-decision-bg);
    color: var(--kind-decision-text);
  }
  .kindp.kind-preference {
    background: var(--kind-preference-bg);
    color: var(--kind-preference-text);
  }
  .kindp.kind-note {
    background: var(--kind-note-bg);
    color: var(--kind-note-text);
  }
  .when.when-fresh {
    color: var(--text-strong);
    font-weight: var(--weight-label);
  }
  .mi-kind {
    font-weight: var(--weight-label);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  /* The statement is the row's link; it covers the whole row. */
  a {
    font-size: 14px;
    font-weight: var(--weight-label);
    line-height: 1.35;
    color: var(--text-strong);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .on a {
    font-weight: var(--weight-strong);
  }
  a:focus-visible {
    outline: 0;
  }
  a::after {
    content: "";
    position: absolute;
    inset: 0;
    border-radius: inherit;
  }
  .meta-l {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 6px;
    min-width: 0;
    font-size: 12px;
    color: var(--text-faint);
  }
  .mi-who {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .mi-who :global(.mark.sm) {
    width: 14px;
    height: 14px;
  }
  .pills {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .when {
    font-size: 12px;
    color: var(--text-faint);
    white-space: nowrap;
  }
  .top {
    display: none;
  }
  .kindp {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 22px;
    padding: 0 8px;
    border-radius: var(--radius-pill);
    background: var(--surface-muted);
    font-size: 12px;
    font-weight: var(--weight-label);
    color: var(--text-body);
  }
  /* On a phone a row is a card row: the tile, then the kind as a pill and the
     time over the statement, the kind's word left out. */
  @container (max-width: 600px) {
    .mi {
      grid-template-columns: auto minmax(0, 1fr);
      padding: 13px 14px;
      border-radius: 0;
    }
    /* Without the preview beside the list, no row is singled out. */
    .mi.on:not(:hover) {
      background: transparent;
    }
    .on a {
      font-weight: var(--weight-label);
    }
    .side,
    .mi-kind,
    .mi-kind + .sep {
      display: none;
    }
    .top {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 10px;
    }
    a {
      font-size: 14.5px;
    }
  }
</style>
