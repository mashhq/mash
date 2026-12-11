<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionProjects from "./ReflectionProjects.svelte";

// "Your habits by project": each large project's counts and tendencies.
const context = reflectionCurrent.context;
const projects = reflectionCurrent.writeup?.projects ?? [];
const { Story } = defineMeta({
  title: "Blocks/ReflectionProjects",
  component: ReflectionProjects,
  args: { projects, context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="closed"><ReflectionProjects {projects} {context} /></Case>
    <Case label="a tendency opened onto its message"><ReflectionProjects {projects} {context} opened={["billing-service/0"]} /></Case>
    <Case label="written before icons, with no model to match them: the section's plain glyph"><ReflectionProjects projects={projects.map((project) => ({ ...project, tendencies: project.tendencies.map((item) => ({ ...item, icon: null })) }))} {context} /></Case>
    <Case label="one project"><ReflectionProjects projects={projects.slice(0, 1)} {context} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: ["billing-service/0"] }} />
