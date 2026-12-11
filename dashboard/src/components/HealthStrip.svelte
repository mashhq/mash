<script lang="ts">
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import type { Snippet } from "svelte";
import Icon from "$lib/components/Icon.svelte";
import type { Area, Fix } from "../lib/health";
import IssueCard from "./IssueCard.svelte";
import ToneIcon from "./ToneIcon.svelte";

// Mash's health as one line per area: a tick and a few words when it works,
// a quiet mark when it is off on purpose, and under an area that needs
// something, a card for each thing with its one fix. Each line leads to the
// page holding that area's details.
let {
  areas,
  plugin,
}: {
  areas: readonly Area[];
  /** Draws the plugin fix, where the page can do it. */
  plugin?: Snippet<[Extract<Fix, { kind: "plugin" }>]> | undefined;
} = $props();
const tone: Record<string, string> = {
  ok: "Working",
  warn: "Needs attention",
  bad: "Not working",
  idle: "Off",
  unknown: "Not checked",
};
</script>

<section class="hs" aria-label="Health">
  <ul class="card hs-list">
    {#each areas as area (area.key)}
      <li class="hs-a" class:open={area.issues.length > 0}>
        <a class="hs-l" href={area.href}>
          <ToneIcon tone={area.tone} size={15} label={tone[area.tone]} />
          <strong>{area.label}</strong>
          <span class="hs-t">{area.text}</span>
          <Icon icon={CaretRightIcon} size={13} />
        </a>
        {#each area.notes as note (note)}<p class="hs-n" title={note}>{note}</p>{/each}
        {#if area.issues.length}
          <div class="hs-i">{#each area.issues as issue (issue.id)}<IssueCard {issue} {plugin} />{/each}</div>
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  .hs-list {
    margin: 0;
    padding: 4px 0;
    list-style: none;
  }
  .hs-a + .hs-a {
    border-top: var(--border-divider);
  }
  .hs-l {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 38px;
    padding: 4px 14px;
    font-size: 13.5px;
    color: var(--text-body);
  }
  .hs-l:hover {
    background: var(--surface-hover);
    color: var(--text-strong);
  }
  .hs-l strong {
    flex: none;
    width: 76px;
    font-weight: var(--weight-label);
    color: var(--text-strong);
  }
  .hs-t {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }
  .hs-l > :global(svg) {
    flex: none;
    color: var(--text-faint);
  }
  .hs-n {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    margin: -6px 0 0;
    padding: 0 14px 8px 39px;
    font-size: 12.5px;
    color: var(--text-faint);
  }
  .hs-i {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 2px 12px 12px;
  }
</style>
