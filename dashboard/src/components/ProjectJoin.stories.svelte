<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { screen } from "storybook/test";
import { projectChoices } from "../lib/projects";
import { projectGroups, projects } from "../stories/fixtures";
import ProjectJoin from "./ProjectJoin.svelte";

// Link: one alias joins a folder to a project (Add to a project), or another
// project's identifiers to this one (Merge). Nothing is rewritten.
const choices = projectChoices(projects.projects, projectGroups);
const { Story } = defineMeta({
  title: "Blocks/ProjectJoin",
  component: ProjectJoin,
  args: {
    open: true,
    fixed: {
      key: "laptop:/home/sam/scratch/sign-in-debug",
      name: "/home/sam/scratch/sign-in-debug",
    },
    choices,
    revision: projects.revision,
  },
});
</script>

<Story name="Add a folder to a project" />

<Story
  name="Merge into this project"
  args={{
    into: true,
    fixed: { key: "github.com/harbor-goods/storefront", name: "storefront" },
    choices: choices.filter((choice) => choice.name !== "storefront"),
  }}
/>

<Story
  name="Chosen"
  play={async ({ userEvent }) => {
    await userEvent.click(await screen.findByRole("combobox", { name: "Project to join" }));
    await userEvent.click(await screen.findByRole("option", { name: "storefront" }));
    await screen.findByText(/will count as part of storefront/);
  }}
/>
