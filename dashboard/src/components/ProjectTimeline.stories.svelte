<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { projectTimelineResult, required } from "../stories/fixtures";
import { recurringTimeline } from "./ProjectTimeline.fixtures";
import ProjectTimeline from "./ProjectTimeline.svelte";

const timeline = required(projectTimelineResult.phases ?? undefined, "timeline");
const gapStart = required(timeline.activity[8], "activity bin").period;
const gapEnd = new Date(Date.parse(gapStart) + 2 * 86_400_000).toISOString().slice(0, 10);
const gapResult = {
  ...projectTimelineResult,
  phases: {
    ...timeline,
    phases: timeline.phases.filter((phase) => phase.end <= gapStart || phase.start >= gapEnd),
    activity: timeline.activity.filter((bin) => bin.period < gapStart || bin.period >= gapEnd),
    gaps: [{ start: gapStart, end: gapEnd, label: "No analysed conversations" }],
    coverage: { ...timeline.coverage, undated_units: 4, unknown_time_messages: 4 },
  },
};

const { Story } = defineMeta({
  title: "Blocks/ProjectTimeline",
  component: ProjectTimeline,
  args: {
    result: projectTimelineResult,
    timeZone: "UTC",
    presentation: defaultThemePresentation(),
    busy: false,
    onpresentation: () => {},
    onchange: () => {},
    onsettings: () => {},
    onrefresh: () => {},
    onsave: () => {},
    onback: () => {},
  },
});
</script>
<Story name="Recurring phases" />
<Story name="Dense recurring phases" args={{ result: recurringTimeline(1000) }} />
<Story name="Phase ceiling" args={{ result: recurringTimeline(10000) }} />
<Story name="Sparse phases" args={{ result: recurringTimeline(60, { daysBetween: 30 }) }} />
<Story name="Dense changes" args={{ result: recurringTimeline(1000, { focusChanges: true }) }} />
<Story name="Dense fortnight" args={{ result: recurringTimeline(350, { topicCount: 50, topicsPerPeriod: 50 }) }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Refreshing" args={{ busy: true }} />
<Story name="Older saved view" args={{ result: { ...projectTimelineResult, phases: null } }} />
<Story name="No phases" args={{ result: { ...projectTimelineResult, phases: projectTimelineResult.phases ? { ...projectTimelineResult.phases, phases: [], markers: [] } : null } }} />
<Story name="Saved label" args={{ presentation: { ...defaultThemePresentation(), labels: [{ signature: projectTimelineResult.phases?.phases[0]?.id ?? "", label: "Reliability work" }] } }} />
<Story name="Sampled history" args={{ result: { ...projectTimelineResult, coverage: { ...projectTimelineResult.coverage, sampled: true } } }} />
<Story name="Gap and undated dialogue" args={{ result: gapResult }} />
<Story name="Gap and undated dialogue phone" args={{ result: gapResult }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No dated dialogue" args={{ result: { ...projectTimelineResult, phases: { ...timeline, phases: [], markers: [], coverage: { ...timeline.coverage, dated_units: 0, undated_units: timeline.coverage.analysed_units } } } }} />
