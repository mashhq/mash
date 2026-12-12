<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { dayOf, dayStart } from "../lib/zoneDays";
import { projectTimelineResult } from "../stories/fixtures";
import ProjectTimelineDetails from "./ProjectTimelineDetails.svelte";

// The same run counted in New York: its units begin New York days.
const newYork = {
  ...projectTimelineResult,
  provenance: {
    ...projectTimelineResult.provenance,
    request: { ...projectTimelineResult.provenance.request, time_zone: "America/New_York" },
  },
  timelineUnits: (projectTimelineResult.timelineUnits ?? []).map((unit) => ({
    ...unit,
    timestamps: unit.timestamps.map((time) => dayStart(dayOf(time, "UTC"), "America/New_York")),
  })),
};

const { Story } = defineMeta({
  title: "Blocks/ProjectTimelineDetails",
  component: ProjectTimelineDetails,
  args: {
    result: projectTimelineResult,
    phase: projectTimelineResult.phases?.phases[0] ?? null,
    presentation: defaultThemePresentation(),
    onpresentation: () => {},
  },
});
async function editLabel({ canvasElement }: { canvasElement: HTMLElement }): Promise<void> {
  const button = [...canvasElement.querySelectorAll("button")].find(
    (item) => item.textContent?.trim() === "Edit label",
  );
  button?.click();
}
</script>
<Story name="Supporting conversations" />
<Story name="Editing label" play={editLabel} />
<Story name="Home time zone" args={{ result: newYork }} />
<Story name="Focus change" args={{ phase: null, marker: projectTimelineResult.phases?.markers[0] ?? null }} />
<Story name="No supporting conversations" args={{ result: { ...projectTimelineResult, timelineUnits: [] } }} />
