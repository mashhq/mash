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
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: [0] }} />
