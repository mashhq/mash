<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { contextFacts } from "../lib/reflectionFacts";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent, reflectionSqlFacts } from "../stories/reflectionFixtures";
import ReflectionNumbers from "./ReflectionNumbers.svelte";

// Three numbers Mash counts for the month.
const facts = contextFacts(reflectionCurrent.context);
const { Story } = defineMeta({
  title: "Blocks/ReflectionNumbers",
  component: ReflectionNumbers,
  args: { facts },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="with the runtime: peak hour"><ReflectionNumbers {facts} /></Case>
    <Case label="SQL only: prompts instead of the hour"><ReflectionNumbers facts={reflectionSqlFacts} /></Case>
    <Case label="a quiet month"><ReflectionNumbers facts={{ ...reflectionSqlFacts, busiestWeekday: null, daysActive: 0, prompts: 0 }} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
