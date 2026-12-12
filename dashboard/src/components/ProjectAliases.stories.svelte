<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { knownBy } from "../lib/projects";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { projectNamed } from "../stories/fixtures";
import ProjectAliases from "./ProjectAliases.svelte";

// "Also known as": addresses, then folders per machine with worktrees as one
// row, each with how it was attached; alias rows can be detached.
const storefront = projectNamed("storefront");
const billing = projectNamed("billing-service");
const runbooks = projectNamed("Runbooks");
const detach = () => {};
const { Story } = defineMeta({
  title: "Blocks/ProjectAliases",
  component: ProjectAliases,
  args: {
    name: "storefront",
    groups: knownBy(storefront.group.key, storefront.project, storefront.group),
    detach,
  },
});
</script>

<Story name="Renamed repository" />

<Story name="States" asChild>
  <Cases>
    <Case label="worktrees" note="folders beside one another, as one row"><ProjectAliases name="billing-service" groups={knownBy(billing.group.key, billing.project, billing.group)} {detach} /></Case>
    <Case label="folder project" note="a folder joined by hand"><ProjectAliases name="Runbooks" groups={knownBy(runbooks.group.key, runbooks.project, runbooks.group)} {detach} /></Case>
    <Case label="takes no changes" note="nothing to detach"><ProjectAliases name="storefront" groups={knownBy(storefront.group.key, storefront.project, storefront.group)} /></Case>
  </Cases>
</Story>
