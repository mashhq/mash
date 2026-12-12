<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { projectTimelineResult, required } from "../stories/fixtures";
import ProjectTimelineChart from "./ProjectTimelineChart.svelte";

const timeline = required(projectTimelineResult.phases ?? undefined, "project timeline");
const { Story } = defineMeta({
  title: "Blocks/ProjectTimelineChart",
  component: ProjectTimelineChart,
  args: {
    timeline,
    timeZone: "UTC",
    presentation: defaultThemePresentation(),
    selected: timeline.phases[0]?.id ?? "",
    start: Date.parse(timeline.coverage.start ?? ""),
    end: Date.parse(timeline.coverage.end ?? ""),
    markers: true,
    onselect: () => {},
  },
});
</script>
<Story name="Phase bands and activity" />
<Story name="Changes hidden" args={{ markers: false }} />
<Story name="Home time zone" args={{ timeZone: "America/New_York" }} />
<Story name="Two weeks" args={{ end: Date.parse(timeline.coverage.start ?? "") + 14 * 86400000 }} />
<Story name="Narrow daily phases" args={{ timeline: {
  ...timeline,
  phases: timeline.phases.map((phase) => ({
    ...phase,
    end: new Date(Date.parse(phase.start) + 86400000).toISOString().slice(0, 10),
    activity: phase.activity.slice(0, 1),
  })),
} }} />
