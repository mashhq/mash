<script lang="ts">
import { tick, untrack } from "svelte";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  type FocusChange,
  type ProjectPhase,
  phaseLabel,
  timelineCrossesYears,
  timelineDate,
  timelineRange,
} from "../lib/projectTimeline";
import type { ThemePresentation } from "../lib/themeControls";
import type { ThemeResult } from "../lib/themes";
import ProjectTimelineDetails from "./ProjectTimelineDetails.svelte";

let {
  result,
  presentation,
  scope,
  selected,
  start,
  end,
  markers,
  inlineDetails = false,
  focusRequest = 0,
  phase,
  marker,
  onselect,
  onpresentation,
}: {
  result: ThemeResult;
  presentation: ThemePresentation;
  scope: "local" | "shared";
  selected: string;
  start: number;
  end: number;
  markers: boolean;
  inlineDetails?: boolean;
  focusRequest?: number;
  phase: ProjectPhase | null;
  marker: FocusChange | null;
  onselect: (id: string) => void;
  onpresentation: (value: ThemePresentation) => void;
} = $props();
let page = $state(0);
let container = $state<HTMLDivElement>();
const pageSize = 30;
const showYears = $derived(
  timelineCrossesYears(
    Date.parse(result.phases?.coverage.start ?? ""),
    Date.parse(result.phases?.coverage.end ?? ""),
  ),
);
const items = $derived(
  [
    ...(result.phases?.phases ?? [])
      .filter((phase) => Date.parse(phase.end) > start && Date.parse(phase.start) < end)
      .map((phase) => ({ id: phase.id, start: phase.start, phase, marker: null })),
    ...(markers ? (result.phases?.markers ?? []) : [])
      .filter((marker) => Date.parse(marker.period) >= start && Date.parse(marker.period) < end)
      .map((marker) => ({
        id: `marker:${marker.period}`,
        start: marker.period,
        phase: null,
        marker,
      })),
  ].sort((a, b) => a.start.localeCompare(b.start)),
);
const pageCount = $derived(Math.ceil(items.length / pageSize));
const visible = $derived(items.slice(page * pageSize, (page + 1) * pageSize));
$effect(() => {
  const index = items.findIndex((item) => item.id === selected);
  page = Math.max(0, Math.floor(index / pageSize));
});
$effect(() => {
  if (focusRequest > 0) untrack(() => void focusSelected());
});
function label(item: (typeof items)[number]): string {
  return item.phase
    ? phaseLabel(item.phase, presentation)
    : `Focus shifted to ${result.summaries.find((topic) => topic.id === item.marker?.to_topic_id)?.label ?? "another theme"}`;
}
function changePage(event: Event): void {
  const input = event.currentTarget;
  if (!(input instanceof HTMLInputElement) || !Number.isInteger(input.valueAsNumber)) return;
  page = Math.max(0, Math.min(pageCount - 1, input.valueAsNumber - 1));
}
async function focusSelected(): Promise<void> {
  const index = items.findIndex((item) => item.id === selected);
  page = Math.max(0, Math.floor(index / pageSize));
  await tick();
  container?.querySelector<HTMLButtonElement>('.story-phase[data-state="on"]')?.focus();
}
</script>

<div class="phase-list" class:mobile-story={inlineDetails} bind:this={container}>
  <p>Ordered by start date. Phases can overlap.</p>
  {#if pageCount > 1}
    <nav aria-label="Timeline entries">
      <button class="btn sm" type="button" disabled={page === 0} onclick={() => page -= 1}>Previous entries</button>
      <span>{page * pageSize + 1}–{Math.min((page + 1) * pageSize, items.length)} of {items.length}</span>
      <button class="btn sm" type="button" disabled={page + 1 >= pageCount} onclick={() => page += 1}>Next entries</button>
    </nav>
    <label class="page-number">Page <input aria-label="Timeline page" type="number" min="1" max={pageCount} value={page + 1} onchange={changePage} /> of {pageCount}</label>
  {/if}
  <ToggleGroup.Root type="single" value={selected} onValueChange={(value) => { if (value) onselect(value); }} aria-label="Chronological phases and changes">
    {#each visible as item (item.id)}
      <ToggleGroup.Item value={item.id} class="story-phase">
        <small>{item.phase ? `Phase · ${timelineRange(item.start, item.phase.end, showYears)}` : `Change in focus · ${timelineDate(item.start, showYears)}`}</small>
        <strong>{label(item)}</strong>
      </ToggleGroup.Item>
      {#if inlineDetails && selected === item.id}
        <ProjectTimelineDetails {result} {phase} {marker} {presentation} {scope} {onpresentation} />
      {/if}
    {/each}
  </ToggleGroup.Root>
  {#if !items.length}<p>No phases or changes in this date range.</p>{/if}
</div>

<style>
  .phase-list { display: grid; gap: 10px; padding: 10px; }
  p { color: var(--text-muted); font-size: 12px; margin: 0 0 4px; }
  nav { display: flex; gap: 8px; align-items: center; justify-content: space-between; flex-wrap: wrap; }
  nav span { color: var(--text-muted); font-size: 11px; }
  .page-number { display: flex; align-items: center; gap: 6px; color: var(--text-muted); font-size: 12px; }
  input { width: 68px; padding: 4px 6px; color: var(--text-body); background: var(--surface-field); border: var(--border-outline); border-radius: var(--radius-field); }
  .phase-list :global([data-slot="toggle-group"]) { display: grid; gap: 10px; padding: 0; background: none; }
  .phase-list :global([data-slot="toggle-group-indicator"]) { display: none; }
  .phase-list :global(.story-phase) { display: grid; width: 100%; text-align: left; gap: 6px; padding: 14px; border: var(--border-outline); background: var(--surface-raised); }
  .phase-list :global(.story-phase small) { font-size: 11px; color: var(--text-muted); }
  .phase-list :global(.story-phase strong) { font-size: 15px; overflow-wrap: anywhere; }
  .phase-list :global(.story-phase[data-state="on"]) { border-color: var(--accent); }
</style>
