<script lang="ts">
import DiamondIcon from "phosphor-svelte/lib/DiamondIcon";
import { MediaQuery } from "svelte/reactivity";
import Icon from "$lib/components/Icon.svelte";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  type ProjectTimeline,
  phaseLabel,
  timelineCrossesYears,
  timelineDate,
  timelineRange,
} from "../lib/projectTimeline";
import { timelineLanes, timelinePosition } from "../lib/projectTimelineLayout";
import type { ThemePresentation } from "../lib/themeControls";
import { zoneName } from "../lib/zoneDays";

let {
  timeline,
  presentation,
  selected,
  start,
  end,
  markers,
  onselect,
  onzoom = () => {},
  timeZone,
}: {
  timeline: ProjectTimeline;
  /** The zone the analysis counted its days in, which the axis names. */
  timeZone: string;
  presentation: ThemePresentation;
  selected: string;
  start: number;
  end: number;
  markers: boolean;
  onselect: (id: string) => void;
  onzoom?: (id: string) => void | Promise<void>;
} = $props();
const phone = new MediaQuery("(max-width: 760px)");
const showYears = $derived(
  timelineCrossesYears(
    Date.parse(timeline.coverage.start ?? ""),
    Date.parse(timeline.coverage.end ?? ""),
  ),
);
let chartWidth = $state(900);
const lanes = $derived(timelineLanes(timeline.phases, start, end, chartWidth - 166));
const grouped = $derived(lanes.some((lane) => lane.bands.some((band) => band.phases.length > 1)));
const palette = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
  "var(--chart-7)",
  "var(--chart-8)",
];
const colors = $derived(
  new Map(
    [...new Set(timeline.phases.map((phase) => phase.topic_id))].map((id, index) => [
      id,
      palette[index % palette.length],
    ]),
  ),
);
const selectedPhase = $derived(timeline.phases.find((phase) => phase.id === selected));
const bins = $derived(
  timeline.activity.filter((bin) => Date.parse(bin.end) > start && Date.parse(bin.period) < end),
);
const denseActivity = $derived(
  bins.some(
    (bin) =>
      ((Date.parse(bin.end) - Date.parse(bin.period)) / (end - start)) *
        (chartWidth - (phone.current ? 24 : 166)) <
      2,
  ),
);
const maximum = $derived(Math.max(1, ...timeline.activity.map((bin) => bin.chat_count)));
const ticks = $derived(
  Array.from({ length: 5 }, (_, index) => start + ((end - start - 1) * index) / 4),
);
const gaps = $derived(
  timeline.gaps.filter((gap) => Date.parse(gap.end) > start && Date.parse(gap.start) < end),
);
const visibleMarkers = $derived(
  timeline.markers.filter(
    (marker) => Date.parse(marker.period) >= start && Date.parse(marker.period) < end,
  ),
);
// Dense change markers remain individually available in the chronological view.
const denseMarkers = $derived(
  visibleMarkers.length > Math.max(1, Math.floor((chartWidth - 166) / 24)),
);
function position(first: number, last: number): string {
  const span = timelinePosition(first, last, start, end);
  return `left:${span.left}%;width:${span.width}%;`;
}
function pick(value: string): void {
  if (value && !value.startsWith("group:")) onselect(value);
}
function explore(event: KeyboardEvent, id: string): void {
  if (event.key !== "Enter" && event.key !== " ") return;
  event.preventDefault();
  void onzoom(id);
}
</script>

<div class="timeline-chart" bind:clientWidth={chartWidth}>
  <div class="axis">
    <span>{zoneName(timeZone)}</span>
    <div>
      {#each ticks as tick (tick)}
        <time datetime={new Date(tick).toISOString()}>
          {timelineDate(new Date(tick).toISOString(), showYears)}
        </time>
      {/each}
    </div>
  </div>
  {#if !phone.current}
    {#if grouped}
      <p class="resolution-note">Outlined groups summarize separate phases. Select a group to explore its first phase, or browse every phase below.</p>
    {/if}
    {#key `${start}:${end}`}
    <ToggleGroup.Root
      type="single" value={selected} onValueChange={pick}
      aria-label="Project phases" class="phase-grid"
    >
      <div class="gap-layer" style:top={markers ? "36px" : "0"}>
        {#each gaps as gap (gap.start)}
          <div
            class="gap" style={position(Date.parse(gap.start), Date.parse(gap.end))}
            title={`${gap.label}, ${timelineRange(gap.start, gap.end, showYears)}`}
          ></div>
        {/each}
      </div>
      {#if markers}
        <span class="marker-label">Changes in focus</span>
        <div class="marker-track">
          {#if denseMarkers}
            <span class="marker-summary">{visibleMarkers.length} changes · browse below or zoom for dates</span>
          {:else}
            {#each visibleMarkers as marker (marker.period)}
              {@const label = lanes.find((lane) => lane.topic.topic_id === marker.to_topic_id)?.topic.topic_label ?? "another theme"}
              <ToggleGroup.Item
                value={`marker:${marker.period}`} class="focus-marker"
                style={`left:${timelinePosition(Date.parse(marker.period), Date.parse(marker.period), start, end).left}%;`}
                aria-label={`Focus changed to ${label}, ${timelineDate(marker.period, showYears)}`}
                title={`Focus changed to ${label}, ${timelineDate(marker.period, showYears)}`}
              >
                <Icon
                  icon={DiamondIcon} size={14}
                  state={selected === `marker:${marker.period}` ? "on" : "rest"}
                />
              </ToggleGroup.Item>
            {/each}
          {/if}
        </div>
      {/if}
      {#each lanes as lane (lane.topic.topic_id)}
        <div class="row-name" title={phaseLabel(lane.topic, presentation)}>
          <i style:background={colors.get(lane.topic.topic_id)}></i>
          <span>{presentation.labels.find((label) => label.signature === lane.topic.signature)?.label ?? lane.topic.topic_label}</span>
        </div>
        <div class="phase-track">
          {#each lane.bands as band (band.phases[0]?.id)}
            {@const phase = band.phases[0]}
            {#if phase}
              {@const aggregate = band.phases.length > 1}
              {@const label = aggregate ? `${band.phases.length} separate phases · explore first phase on ${timelineDate(phase.start, showYears)}` : `${phaseLabel(phase, presentation)}, ${timelineRange(phase.start, phase.end, showYears)}`}
              <ToggleGroup.Item
                value={aggregate ? `group:${phase.id}` : phase.id}
                class={aggregate ? "phase-band phase-group" : "phase-band"}
                onclick={aggregate ? () => onzoom(phase.id) : undefined}
                onkeydown={aggregate ? (event) => explore(event, phase.id) : undefined}
                style={"--phase-color:" + colors.get(phase.topic_id) + ";" + position(band.start, band.end)}
                aria-label={label} title={label}
              >
                <span class="band-label">
                  <strong>{aggregate ? `${band.phases.length} phases` : phaseLabel(phase, presentation)}</strong>
                  <small>{aggregate ? "Explore first phase" : timelineRange(phase.start, phase.end, showYears)}</small>
                </span>
              </ToggleGroup.Item>
            {/if}
          {/each}
        </div>
      {/each}
    </ToggleGroup.Root>
    {/key}
  {/if}
  {#if denseActivity}
    <p class="resolution-note">Activity periods are compressed at this scale. Zoom to inspect gaps.</p>
  {/if}
  <div class="activity" aria-label="Indexed conversations in the analysed selection">
    <span>Conversations<br />per {timeline.interval}</span>
    <div class="activity-track">
      {#each bins as bin (bin.period)}
        <div
          class="activity-cell" style={position(Date.parse(bin.period), Date.parse(bin.end))}
          title={`${timelineRange(bin.period, bin.end, showYears)}, ${bin.chat_count} conversations`}
        >
          <i
            style:height={`${Math.max(3, bin.chat_count / maximum * 54)}px`}
            style:background={selectedPhase && bin.period >= selectedPhase.start && bin.period < selectedPhase.end ? colors.get(selectedPhase.topic_id) : "var(--chart-7)"}
          ></i>
        </div>
      {/each}
      {#each gaps as gap (gap.start)}
        <div
          class="gap" style={position(Date.parse(gap.start), Date.parse(gap.end))}
          title={`${gap.label}, ${timelineRange(gap.start, gap.end, showYears)}`}
        ></div>
      {/each}
    </div>
  </div>
  {#if gaps.length}
    <p class="gap-caption"><i></i>{gaps[0]?.label} · {gaps.map((gap) => timelineRange(gap.start, gap.end, showYears)).join(", ")}</p>
  {/if}
</div>

<style>
  .timeline-chart { padding: 18px; min-width: 0; }
  .axis, .activity { display: grid; grid-template-columns: 130px minmax(0, 1fr); }
  .axis { color: var(--text-muted); font-size: 11px; margin-bottom: 12px; }
  .axis > div { display: flex; justify-content: space-between; gap: 8px; }
  .timeline-chart :global(.phase-grid) { display: grid; grid-template-columns: 130px minmax(0, 1fr); gap: 0; padding: 0; background: none; isolation: isolate; }
  .timeline-chart :global([data-slot="toggle-group-indicator"]) { display: none; }
  .row-name { display: flex; align-items: center; gap: 8px; padding-right: 12px; min-height: 66px; font-size: 12px; color: var(--text-body); border-top: var(--border-divider); }
  .row-name span { display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
  .row-name i { width: 8px; height: 8px; border-radius: var(--radius-round); flex: none; }
  .phase-track { position: relative; min-width: 0; border-top: var(--border-divider); min-height: 66px; }
  .gap-layer { position: absolute; left: 130px; right: 0; bottom: 0; pointer-events: none; }
  .timeline-chart :global(.phase-band) { position: absolute; top: 10px; height: 46px; min-height: 0; min-width: 0; padding: 0; margin: 0; container-type: inline-size; display: block; overflow: hidden; background: var(--phase-color); color: var(--text-on-accent); z-index: 2; border-radius: var(--radius-5); text-align: left; box-shadow: none; }
  .band-label { display: grid; gap: 2px; padding: 6px 10px; }
  .band-label strong, .band-label small { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .band-label strong { font-size: 12px; }
  .band-label small { font-size: 10px; }
  .timeline-chart :global(.phase-band[data-state="on"]) { background: var(--phase-color); color: var(--text-on-accent); outline: 2px solid var(--text-strong); outline-offset: 3px; }
  .timeline-chart :global(.phase-group) { background: var(--surface-rail); color: var(--text-body); border: 1px dashed var(--phase-color); border-radius: var(--radius-4); }
  .marker-track { position: relative; min-width: 0; height: 36px; }
  .marker-label, .marker-summary { color: var(--text-muted); font-size: 11px; align-self: center; }
  .marker-summary { display: block; padding-block: 10px; }
  .timeline-chart :global(.focus-marker) { position: absolute; top: 0; transform: translateX(-50%); padding: 4px; min-width: 20px; color: var(--accent); background: none; box-shadow: none; z-index: 3; }
  .activity { margin-top: 12px; }
  .activity > span { color: var(--text-muted); font-size: 11px; line-height: 1.5; align-self: center; }
  .activity-track { position: relative; min-width: 0; height: 78px; }
  .activity-cell { position: absolute; height: 78px; display: flex; align-items: end; padding-block: 12px; }
  .activity-cell i { display: block; width: 100%; }
  .gap { position: absolute; height: 100%; background: repeating-linear-gradient(135deg, transparent, transparent 4px, var(--line-outline) 4px, var(--line-outline) 5px); pointer-events: none; }
  .gap-caption, .resolution-note { color: var(--text-muted); font-size: 11px; line-height: 1.6; margin: 8px 0; }
  .gap-caption i { display: inline-block; width: 12px; height: 12px; margin-right: 6px; border: var(--border-outline); background: var(--surface-muted); }
  @container (max-width: 90px) { .band-label { visibility: hidden; } }
  @media (max-width: 760px) {
    .timeline-chart { padding: 12px; }
    .axis, .activity { grid-template-columns: minmax(0, 1fr); }
    .axis > span, .activity > span { display: none; }
  }
</style>
