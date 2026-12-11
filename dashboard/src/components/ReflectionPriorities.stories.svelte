<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionPriorities from "./ReflectionPriorities.svelte";

// "What you prioritize": areas as share bars, for the month or one project.
const areas = reflectionCurrent.writeup?.areas ?? [];
const context = reflectionCurrent.context;
const { Story } = defineMeta({
  title: "Blocks/ReflectionPriorities",
  component: ReflectionPriorities,
  args: { areas },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="the month"><ReflectionPriorities {areas} /></Case>
    <Case label="the month, with its chats: each bar opens its chats"><ReflectionPriorities {areas} {context} /></Case>
    <Case label="one project"><ReflectionPriorities {areas} project="billing-service" /></Case>
    <Case label="no project breakdown"><ReflectionPriorities areas={areas.map((area) => ({ ...area, projects: [] }))} /></Case>
    <Case label="a project with nothing tagged"><ReflectionPriorities areas={areas.slice(2, 3)} project="mobile-app" /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
