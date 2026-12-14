<script lang="ts">
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import CaretLeftIcon from "phosphor-svelte/lib/CaretLeftIcon";
import CaretRightIcon from "phosphor-svelte/lib/CaretRightIcon";
import { tick } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import Icon from "$lib/components/Icon.svelte";
import * as Select from "$lib/components/ui/select";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { timelineCrossesYears, timelineRange } from "../lib/projectTimeline";
import type { ThemePresentation } from "../lib/themeControls";
import { analysisZone, scopeLabel } from "../lib/themeScope";
import type { ThemeOptions, ThemeResult } from "../lib/themes";
import ProjectTimelineChart from "./ProjectTimelineChart.svelte";
import ProjectTimelineDetails from "./ProjectTimelineDetails.svelte";
import ProjectTimelineList from "./ProjectTimelineList.svelte";
import ThemeDetails from "./ThemeDetails.svelte";

let {
  result,
  timeZone,
  presentation,
  busy,
  onpresentation,
  onchange,
  onsettings,
  onrefresh,
  onsave,
  onback,
}: {
  result: ThemeResult;
  /** The home time zone the selection's days are shown in. */
  timeZone: string;
  presentation: ThemePresentation;
  busy: boolean;
  onpresentation: (value: ThemePresentation) => void;
  onchange: () => void;
  onsettings: () => void;
  onrefresh: (value: ThemeOptions) => void;
  onsave: () => void;
  onback: () => void;
} = $props();
let selected = $state("");
let zoom = $state("all");
let offset = $state(0);
let markers = $state(true);
let details = $state(false);
let browse = $state(false);
let container = $state<HTMLElement>();
let focusRequest = $state(0);
const phone = new MediaQuery("(max-width: 760px)");
const timeline = $derived(result.phases);
const first = $derived(Date.parse(timeline?.coverage.start ?? "") || 0);
const last = $derived(Date.parse(timeline?.coverage.end ?? "") || first + 86_400_000);
const width = $derived(zoom === "all" ? last - first : Math.min(last - first, 14 * 86_400_000));
const start = $derived(Math.min(Math.max(first, first + offset), Math.max(first, last - width)));
const end = $derived(start + width);
const phase = $derived(timeline?.phases.find((phase) => phase.id === selected) ?? null);
const marker = $derived(
  timeline?.markers.find((marker) => `marker:${marker.period}` === selected) ?? null,
);
$effect(() => {
  if (
    timeline &&
    !timeline.phases.some((phase) => phase.id === selected) &&
    !timeline.markers.some((marker) => `marker:${marker.period}` === selected)
  )
    selected = timeline.phases[0]?.id ?? "";
});
function reset(): void {
  zoom = "all";
  offset = 0;
  markers = true;
  selected = timeline?.phases[0]?.id ?? "";
}
function changeInterval(value: string): void {
  if (value !== "day" && value !== "week" && value !== "month") return;
  onrefresh({
    ...result.provenance.request,
    timeline: {
      interval: value,
      min_share: timeline?.min_share ?? 0.15,
      min_units: timeline?.min_units ?? 1,
    },
  });
}
function changeZoom(value: string): void {
  if (!value) return;
  zoom = value;
  offset = phase ? Math.max(0, Date.parse(phase.start) - first) : 0;
}
function select(value: string): void {
  if (value) selected = value;
}
async function zoomTo(value: string): Promise<void> {
  const target = timeline?.phases.find((phase) => phase.id === value);
  if (!target) return;
  selected = value;
  zoom = "fortnight";
  offset = Math.max(0, Date.parse(target.start) - first);
  await tick();
  const band = container?.querySelector<HTMLButtonElement>(
    '.phase-band:not(.phase-group)[data-state="on"]',
  );
  if (band) {
    band.focus();
    return;
  }
  browse = true;
  focusRequest += 1;
}
</script>

<section class="project-timeline" bind:this={container}>
  <header>
    <div>
      <h2>Project timeline</h2>
      <p>{scopeLabel(result.provenance.request, timeZone)}</p>
    </div>
    <div class="actions">
      <button class="btn" type="button" onclick={onback}>New timeline</button>
      <button class="btn" type="button" onclick={onsave}>Save chart</button>
    </div>
  </header>
  <div class="scope-controls">
    <div class="actions">
      <button class="btn sm" type="button" onclick={onchange}>Change selection</button>
      <button class="btn sm" type="button" onclick={onsettings}>Refine</button>
      <button class="btn sm" type="button" onclick={() => details = true}>Details</button>
      <Select.Root type="single" value={timeline?.interval ?? "day"} onValueChange={changeInterval}>
        <Select.Trigger class="interval-select" aria-label="Timeline interval" disabled={busy}>
          {timeline?.interval === "month" ? "Monthly" : timeline?.interval === "week" ? "Weekly" : "Daily"}
        </Select.Trigger>
        <Select.Content>
          <Select.Item value="day" label="Daily" />
          <Select.Item value="week" label="Weekly" />
          <Select.Item value="month" label="Monthly" />
        </Select.Content>
      </Select.Root>
    </div>
    <button class="btn sm" type="button" disabled={busy} onclick={() => onrefresh(result.provenance.request)}>
      <Icon icon={ArrowClockwiseIcon} size={14} />
      {busy ? "Refreshing…" : "Refresh"}
    </button>
  </div>
  {#if !timeline}
    <div class="empty">
      <h3>Refresh to build a project timeline</h3>
      <p>This saved chart predates project phases.</p>
      <button class="btn p" type="button" disabled={busy} onclick={() => changeInterval("day")}>
        Build timeline
      </button>
    </div>
  {:else if !timeline.phases.length}
    <div class="empty">
      <h3>No phases found in this selection</h3>
      <p>{timeline.coverage.dated_units ? "Try a wider date range or adjust the theme settings." : "No dated conversations are available for this timeline."}</p>
      <button class="btn" type="button" onclick={onchange}>Change selection</button>
    </div>
  {:else}
    <div class="timeline-layout">
      <div class="timeline-panel">
        <div class="toolbar">
          <ToggleGroup.Root type="single" value={zoom} onValueChange={changeZoom} aria-label="Timeline zoom">
            <ToggleGroup.Item value="all">All time</ToggleGroup.Item>
            <ToggleGroup.Item value="fortnight">Two weeks</ToggleGroup.Item>
          </ToggleGroup.Root>
          <div class="navigation">
            <button
              class="btn icon sm" type="button" aria-label="Previous week" disabled={start <= first}
              onclick={() => offset = Math.max(0, start - first - 7 * 86_400_000)}
            ><Icon icon={CaretLeftIcon} size={16} /></button>
            <span>{timelineRange(new Date(start).toISOString(), new Date(end).toISOString(), timelineCrossesYears(first, last))}</span>
            <button
              class="btn icon sm" type="button" aria-label="Next week" disabled={end >= last}
              onclick={() => offset = start - first + 7 * 86_400_000}
            ><Icon icon={CaretRightIcon} size={16} /></button>
          </div>
          <label><Switch checked={markers} onCheckedChange={(checked) => markers = checked} />Changes in focus</label>
          {#if zoom !== "all" || offset !== 0 || !markers || selected !== timeline.phases[0]?.id}
            <button class="btn sm" type="button" onclick={reset}>Reset</button>
          {/if}
        </div>
        <ProjectTimelineChart {timeline} timeZone={analysisZone(result.provenance.request)} {presentation} {selected} {start} {end} {markers} onselect={select} onzoom={zoomTo} />
        {#if !phone.current}
          <button class="btn sm browse" type="button" aria-expanded={browse} onclick={() => browse = !browse}>
            {browse ? "Hide chronological list" : "Browse phases and changes"}
          </button>
        {/if}
        {#if phone.current || browse}
          <ProjectTimelineList
            {focusRequest}
            {result} {presentation} {selected} {start} {end} {markers} {phase} {marker}
            inlineDetails={phone.current} onselect={select} {onpresentation}
          />
        {/if}
      </div>
      {#if !phone.current}<aside>
        {#if phase || marker}
          <ProjectTimelineDetails {result} {phase} {marker} {presentation} {onpresentation} />
        {/if}
      </aside>{/if}
    </div>
  {/if}
  {#if timeline?.coverage.undated_units}
    <p class="notice">{timeline.coverage.undated_units} undated {result.unit}s are outside the timeline.</p>
  {/if}
  {#if result.coverage.sampled}
    <p class="notice">This timeline uses a repeatable sample of {result.coverage.analysed_units} {result.unit}s.</p>
  {/if}
  {#each [...new Set([...(timeline?.warnings ?? []), ...result.warnings])] as warning (warning)}
    <p class="notice">{warning}</p>
  {/each}
</section>
{#if details}
  <ThemeDetails {result} {timeZone} previous={null} {presentation} onclose={() => details = false} />
{/if}

<style>
  .project-timeline { display: grid; gap: 20px; min-width: 0; }
  header, .scope-controls { display: flex; justify-content: space-between; align-items: center; gap: 16px; flex-wrap: wrap; }
  h2 { font-size: 30px; letter-spacing: -0.035em; margin: 0; }
  p { color: var(--text-muted); font-size: 13px; line-height: 1.6; margin: 8px 0 0; }
  .actions { display: flex; gap: 8px; flex-wrap: wrap; }
  .timeline-layout { display: grid; grid-template-columns: minmax(0, 1fr) 330px; gap: 20px; align-items: start; }
  .timeline-panel { min-width: 0; border: var(--border-outline); border-radius: var(--radius-9); background: var(--surface-rail); }
  .toolbar { padding: 14px; border-bottom: var(--border-divider); display: flex; align-items: center; flex-wrap: wrap; gap: 12px; }
  .navigation { display: flex; align-items: center; gap: 8px; font-size: 12px; }
  .toolbar label { display: flex; align-items: center; gap: 8px; color: var(--text-muted); font-size: 12px; }
  .empty { padding: 54px 24px; border: var(--border-outline); border-radius: var(--radius-9); text-align: center; }
  .empty h3 { margin: 0; font-size: 18px; }
  .empty button { margin-top: 20px; }
  .browse { margin: 0 18px 14px; }
  .notice { margin: 0; }
  @media (max-width: 1250px) { .timeline-layout { grid-template-columns: minmax(0, 1fr); } }
  @media (max-width: 760px) {
    .project-timeline { gap: 12px; }
    header { gap: 10px; }
    h2 { font-size: 26px; }
    .scope-controls { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 6px; }
    .scope-controls .actions { display: contents; }
    .scope-controls :global(.interval-select) { width: 100%; min-width: 0; }
    .toolbar { display: grid; grid-template-columns: auto auto; padding: 10px; gap: 8px; }
    .toolbar :global([data-slot="toggle-group-item"]) { padding-inline: 8px; font-size: 11px; }
    .navigation { gap: 3px; font-size: 11px; justify-content: end; }
    .navigation span { max-width: 120px; text-align: center; }
    .navigation .btn { width: 24px; height: 28px; }
    .toolbar > .btn { justify-self: end; }
  }
</style>
