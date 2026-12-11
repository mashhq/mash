<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionObservations from "./ReflectionObservations.svelte";

// "Where you work well": observations that open onto their evidence.
const context = reflectionCurrent.context;
const observations = reflectionCurrent.writeup?.observations ?? [];
const { Story } = defineMeta({
  title: "Blocks/ReflectionObservations",
  component: ReflectionObservations,
  args: { observations, context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="closed"><ReflectionObservations {observations} {context} /></Case>
    <Case label="first opened onto its messages"><ReflectionObservations {observations} {context} opened={[0]} /></Case>
    <Case label="one project's messages: its colour"><ReflectionObservations observations={observations.map((item) => ({ ...item, evidence: item.evidence.slice(-1) }))} {context} /></Case>
    <Case label="written before icons, with no model to match them: the section's plain glyph"><ReflectionObservations observations={observations.map((item) => ({ ...item, icon: null }))} {context} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: [0] }} />
