<script lang="ts">
import DiamondIcon from "phosphor-svelte/lib/DiamondIcon";
import Icon from "$lib/components/Icon.svelte";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  type ProjectTimeline,
  phaseLabel,
  timelineDate,
  timelineRange,
} from "../lib/projectTimeline";
import type { ThemePresentation } from "../lib/themeControls";

let {
  timeline,
  presentation,
  selected,
  start,
  end,
  markers,
  onselect,
}: {
  timeline: ProjectTimeline;
  presentation: ThemePresentation;
  selected: string;
  start: number;
  end: number;
  markers: boolean;
  onselect: (id: string) => void;
} = $props();
const topics = $derived([
  ...new Map(timeline.phases.map((phase) => [phase.topic_id, phase])).values(),
]);
const phases = $derived(
  timeline.phases.filter((phase) => Date.parse(phase.end) > start && Date.parse(phase.start) < end),
);
const bins = $derived(
  timeline.activity.filter((bin) => Date.parse(bin.end) > start && Date.parse(bin.period) < end),
);
const maximum = $derived(Math.max(1, ...timeline.activity.map((bin) => bin.chat_count)));
const selectedPhase = $derived(timeline.phases.find((phase) => phase.id === selected));
const ticks = $derived(
  Array.from({ length: 5 }, (_, index) => start + ((end - start - 1) * index) / 4),
);
const gaps = $derived(
  timeline.gaps.filter((gap) => Date.parse(gap.end) > start && Date.parse(gap.start) < end),
);
function column(first: string, last: string): string {
  const left = Math.max(0, Math.floor(((Date.parse(first) - start) / (end - start)) * 100));
  const right = Math.min(100, Math.ceil(((Date.parse(last) - start) / (end - start)) * 100));
  return `${left + 2} / ${Math.max(left + 3, right + 2)}`;
}
function color(topic: string): string {
  const colors = [
    "var(--chart-1)",
    "var(--chart-2)",
    "var(--chart-3)",
    "var(--chart-4)",
    "var(--chart-5)",
    "var(--chart-6)",
    "var(--chart-7)",
    "var(--chart-8)",
  ];
  return (
    colors[topics.findIndex((phase) => phase.topic_id === topic) % colors.length] ??
    colors[0] ??
    "var(--chart-1)"
  );
}
</script>

<div class="timeline-chart">
  <div class="axis">
    <span>UTC</span>
    <div>
      {#each ticks as tick (tick)}
        <time datetime={new Date(tick).toISOString()}>{timelineDate(new Date(tick).toISOString())}</time>
      {/each}
    </div>
  </div>
  <ToggleGroup.Root
    type="single" value={selected} onValueChange={(value) => { if (value) onselect(value); }}
    aria-label="Project phases" class="phase-grid"
  >
    {#each topics as topic, index (topic.topic_id)}
      <div class="row-name" style:grid-row={index + 2} style:grid-column="1" title={topic.topic_label}>
        <i style:background={color(topic.topic_id)}></i>
        <span>{presentation.labels.find((label) => label.signature === topic.signature)?.label ?? topic.topic_label}</span>
      </div>
      <div class="row-line" style:grid-row={index + 2}></div>
    {/each}
    {#each gaps as gap (gap.start)}
      <div
        class="gap" style:grid-column={column(gap.start, gap.end)}
        style:grid-row={`2 / ${topics.length + 2}`}
        title={`${gap.label}, ${timelineRange(gap.start, gap.end)}`}
      ></div>
    {/each}
    {#if markers}
      <span class="marker-label" style:grid-row="1" style:grid-column="1">Changes in focus</span>
      {#each timeline.markers.filter((marker) => Date.parse(marker.period) >= start && Date.parse(marker.period) < end) as marker (marker.period)}
        {@const label = topics.find((topic) => topic.topic_id === marker.to_topic_id)?.label ?? "Change in focus"}
        <ToggleGroup.Item
          value={`marker:${marker.period}`} class="focus-marker"
          style={`grid-row:1;grid-column:${column(marker.period, marker.period)};`}
          aria-label={`Focus changed to ${label}, ${timelineDate(marker.period)}`}
          title={`Focus changed to ${label}, ${timelineDate(marker.period)}`}
        >
          <Icon icon={DiamondIcon} size={14} state={selected === `marker:${marker.period}` ? "on" : "rest"} />
        </ToggleGroup.Item>
      {/each}
    {/if}
    {#each phases as phase (phase.id)}
      <ToggleGroup.Item
        value={phase.id} class="phase-band"
        style={`--phase-color:${color(phase.topic_id)};grid-row:${topics.findIndex((topic) => topic.topic_id === phase.topic_id) + 2};grid-column:${column(phase.start, phase.end)}`}
        aria-label={`${phaseLabel(phase, presentation)}, ${timelineRange(phase.start, phase.end)}`}
        title={`${phaseLabel(phase, presentation)}, ${timelineRange(phase.start, phase.end)}`}
      >
        <strong>{phaseLabel(phase, presentation)}</strong>
        <small>{timelineRange(phase.start, phase.end)}</small>
      </ToggleGroup.Item>
    {/each}
  </ToggleGroup.Root>
  <div class="activity" aria-label="Indexed conversations in the analysed selection">
    <span>Conversations<br />per {timeline.interval}</span>
    {#each bins as bin (bin.period)}
      <div class="activity-cell" style:grid-column={column(bin.period, bin.end)} title={`${timelineRange(bin.period, bin.end)}, ${bin.chat_count} conversations`}>
        <i
          style:height={`${Math.max(3, bin.chat_count / maximum * 54)}px`}
          style:background={selectedPhase && bin.period >= selectedPhase.start && bin.period < selectedPhase.end ? color(selectedPhase.topic_id) : "var(--chart-7)"}
        ></i>
      </div>
    {/each}
    {#each gaps as gap (gap.start)}
      <div class="activity-gap" style:grid-column={column(gap.start, gap.end)} title={`${gap.label}, ${timelineRange(gap.start, gap.end)}`}></div>
    {/each}
  </div>
  {#if gaps.length}
    <p class="gap-caption"><i></i>{gaps[0]?.label} · {gaps.map((gap) => timelineRange(gap.start, gap.end)).join(", ")}</p>
  {/if}
</div>

<style>
  .timeline-chart { --phase-color: var(--chart-1); padding: 18px; min-width: 0; }
  .axis { display: grid; grid-template-columns: 130px 1fr; gap: 0; color: var(--text-muted); font-size: 11px; margin-bottom: 12px; }
  .axis > div { display: flex; justify-content: space-between; gap: 8px; }
  .timeline-chart :global(.phase-grid) { display: grid; grid-template-columns: 130px repeat(100, minmax(0, 1fr)); gap: 0; padding: 0; background: none; isolation: isolate; }
  .timeline-chart :global([data-slot="toggle-group-indicator"]) { display: none; }
  .row-name { display: flex; align-items: center; gap: 8px; padding: 0 12px 0 0; min-height: 66px; font-size: 12px; color: var(--text-body); }
  .row-name span { display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
  .row-name i { width: 8px; height: 8px; border-radius: var(--radius-round); flex: none; }
  .row-line { grid-column: 1 / -1; border-top: var(--border-divider); pointer-events: none; }
  .timeline-chart :global(.phase-band) { container-type: inline-size; align-self: center; min-width: 0; min-height: 46px; padding: 8px 10px; margin: 0 2px; display: flex; flex-direction: column; align-items: start; gap: 2px; overflow: hidden; background: var(--phase-color); color: var(--text-on-accent); z-index: 2; border-radius: var(--radius-5); text-align: left; box-shadow: none; }
  .timeline-chart :global(.phase-band[data-state="on"]) { background: var(--phase-color); color: var(--text-on-accent); outline: 2px solid var(--text-strong); outline-offset: 3px; }
  .timeline-chart :global(.phase-band strong), .timeline-chart :global(.phase-band small) { max-width: 100%; text-overflow: ellipsis; overflow: hidden; white-space: nowrap; }
  .timeline-chart :global(.phase-band strong) { font-size: 12px; }
  .timeline-chart :global(.phase-band small) { font-size: 10px; }
  .gap { z-index: 1; background: var(--surface-well); border-inline: 1px dashed var(--line-strong); min-width: 0; }
  .gap-caption { display: flex; align-items: start; gap: 8px; margin: 8px 0 0; font-size: 11px; line-height: 1.6; color: var(--text-muted); }
  .gap-caption i { width: 18px; height: 12px; margin-top: 3px; flex: none; border: 1px dashed var(--line-strong); }
  .marker-label { color: var(--text-muted); font-size: 11px; align-self: center; padding: 8px 0; }
  .timeline-chart :global(.focus-marker) { padding: 4px; min-width: 20px; justify-self: center; color: var(--accent); background: none; box-shadow: none; z-index: 3; }
  .timeline-chart :global(.focus-marker[data-state="on"]) { outline: 1px solid var(--accent); }
  .activity { display: grid; grid-template-columns: 130px repeat(100, minmax(0, 1fr)); min-height: 84px; border-top: var(--border-divider); }
  .activity > span { grid-row: 1; align-self: center; font-size: 11px; color: var(--text-muted); }
  .activity-cell { grid-row: 1; display: flex; align-items: end; padding: 12px 2px; }
  .activity-cell i { display: block; width: 100%; border-radius: var(--radius-2) var(--radius-2) 0 0; }
  .activity-gap { grid-row: 1; margin-block: 12px; border: 1px dashed var(--line-strong); background: var(--surface-well); }
  @container (max-width: 56px) {
    .timeline-chart :global(.phase-band strong), .timeline-chart :global(.phase-band small) { visibility: hidden; }
  }
  @media (max-width: 760px) { .timeline-chart { padding: 12px; } .axis { grid-template-columns: 1fr; } .axis > span { display: none; } .timeline-chart :global(.phase-grid) { display: none; } .activity { grid-template-columns: repeat(101, minmax(0, 1fr)); } .activity > span { display: none; } }
</style>
