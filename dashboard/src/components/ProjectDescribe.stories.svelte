<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { projectNamed, projects } from "../stories/fixtures";
import ProjectDescribe from "./ProjectDescribe.svelte";

// Rename or restyle: a project's name, palette colour and topic icon.
const storefront = projectNamed("storefront");
const infra = projectNamed("infra");
const of = (entry: typeof storefront) => ({
  key: entry.group.key,
  name: entry.project?.name ?? entry.group.name,
  colour: entry.project?.colour ?? null,
  icon: entry.project?.icon ?? null,
});
const { Story } = defineMeta({
  title: "Blocks/ProjectDescribe",
  component: ProjectDescribe,
  args: { open: true, project: of(storefront), revision: projects.revision },
});
</script>

<Story name="Styled project" />

<Story name="Nothing chosen yet" args={{ project: of(infra) }} />
