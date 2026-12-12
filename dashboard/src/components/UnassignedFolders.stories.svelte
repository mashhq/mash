<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { projectChoices, unassigned } from "../lib/projects";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { now, projectGroups, projects } from "../stories/fixtures";
import UnassignedFolders from "./UnassignedFolders.svelte";

// Folders nobody gathered into a project: one calm line, opened to the list,
// each with "Add to a project" where the dashboard takes changes.
const folders = projectGroups.filter((group) =>
  unassigned(
    group.key,
    projects.projects.find((project) => project.key === group.key),
  ),
);
const choices = projectChoices(projects.projects, projectGroups);
const { Story } = defineMeta({
  title: "Blocks/UnassignedFolders",
  component: UnassignedFolders,
  args: { folders, choices, revision: projects.revision, editable: true, now },
});
</script>

<Story name="Closed" />

<Story name="States" asChild>
  <Cases>
    <Case label="open"><UnassignedFolders {folders} {choices} revision={projects.revision} editable open {now} /></Case>
    <Case label="open, takes no changes" note="a dashboard other machines reach without a services configuration"><UnassignedFolders {folders} {choices} revision={projects.revision} editable={false} open {now} /></Case>
  </Cases>
</Story>
