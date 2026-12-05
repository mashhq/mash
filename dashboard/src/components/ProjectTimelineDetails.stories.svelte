<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { projectTimelineResult } from "../stories/fixtures";
import ProjectTimelineDetails from "./ProjectTimelineDetails.svelte";

const { Story } = defineMeta({
  title: "Blocks/ProjectTimelineDetails",
  component: ProjectTimelineDetails,
  args: {
    result: projectTimelineResult,
    phase: projectTimelineResult.phases?.phases[0] ?? null,
    presentation: defaultThemePresentation(),
    scope: "local",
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
<Story name="Focus change" args={{ phase: null, marker: projectTimelineResult.phases?.markers[0] ?? null }} />
<Story name="No supporting conversations" args={{ result: { ...projectTimelineResult, timelineUnits: [] } }} />
