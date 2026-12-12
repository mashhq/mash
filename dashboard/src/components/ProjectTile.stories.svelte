<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { colours } from "../lib/projects";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import ProjectTile from "./ProjectTile.svelte";

// A project's mark in the content: its topic icon on its colour, or a folder
// on a neutral tile until the person chooses either. The rail never draws it.
const { Story } = defineMeta({
  title: "Blocks/ProjectTile",
  component: ProjectTile,
  args: { colour: "chart-1", icon: "layout" },
});
</script>

<Story name="Default" />

<Story name="Colours" asChild>
  <Cases row>
    {#each colours as colour (colour)}<Case label={colour}><ProjectTile {colour} icon="rocket" /></Case>{/each}
  </Cases>
</Story>

<Story name="Sizes and states" asChild>
  <Cases row>
    <Case label="large" note="a project's page"><ProjectTile colour="chart-4" icon="credit-card" size="large" /></Case>
    <Case label="row" note="the Projects page"><ProjectTile colour="chart-4" icon="credit-card" /></Case>
    <Case label="mini" note="a chat's or a memory's details"><ProjectTile colour="chart-4" icon="credit-card" size="mini" /></Case>
    <Case label="nothing chosen" note="a folder, neutral"><ProjectTile colour={null} icon={null} /></Case>
    <Case label="colour only"><ProjectTile colour="chart-2" icon={null} /></Case>
    <Case label="icon only"><ProjectTile colour={null} icon="book-open" /></Case>
    <Case label="unknown icon" note="from a newer Mash"><ProjectTile colour="chart-3" icon="sparkle" /></Case>
  </Cases>
</Story>
