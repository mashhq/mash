<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { projectTimelineResult } from "../stories/fixtures";
import { recurringTimeline } from "./ProjectTimeline.fixtures";
import ProjectTimelineList from "./ProjectTimelineList.svelte";

const dense = recurringTimeline(1000);
const { Story } = defineMeta({
  title: "Blocks/ProjectTimelineList",
  component: ProjectTimelineList,
  args: {
    result: projectTimelineResult,
    presentation: defaultThemePresentation(),
    scope: "local",
    selected: projectTimelineResult.phases?.phases[0]?.id ?? "",
    phase: projectTimelineResult.phases?.phases[0] ?? null,
    marker: null,
    start: Date.parse(projectTimelineResult.phases?.coverage.start ?? ""),
    end: Date.parse(projectTimelineResult.phases?.coverage.end ?? ""),
    markers: true,
    onselect: () => {},
    onpresentation: () => {},
  },
});
</script>
<Story name="Chronological entries" />
<Story name="Inline evidence" args={{ inlineDetails: true }} />
<Story name="Paginated recurrences" args={{ result: dense, selected: "", phase: null, start: Date.parse("2026-01-01"), end: Date.parse(dense.phases?.coverage.end ?? "") }} />
<Story name="Empty range" args={{ start: 0, end: 86400000 }} />
