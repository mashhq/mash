<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionChoices, reflectionPeriod } from "../stories/reflectionFixtures";
import ReflectionPeriod from "./ReflectionPeriod.svelte";

// The month a reflection covers: the last complete one by default, this
// month so far first in the list.
const { Story } = defineMeta({
  title: "Blocks/ReflectionPeriod",
  component: ReflectionPeriod,
  args: { choices: reflectionChoices, value: reflectionPeriod, onchange: () => undefined },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases row>
    <Case label="last complete month"><ReflectionPeriod choices={reflectionChoices} value={reflectionPeriod} onchange={() => undefined} /></Case>
    <Case label="this month so far"><ReflectionPeriod choices={reflectionChoices} value={reflectionChoices[0] ?? reflectionPeriod} onchange={() => undefined} /></Case>
  </Cases>
</Story>
