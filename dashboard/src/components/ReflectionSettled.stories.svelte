<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import {
  reflectionCurrent,
  settledChanged,
  settledMemory,
  settledOne,
} from "../stories/reflectionFixtures";
import ReflectionSettled from "./ReflectionSettled.svelte";

// "What you settled": the memory a month saved by project, what it replaced
// and what it withdrew, each opening onto the record and the words it cites.
// With the month's context a project's bar is in its colour on the page.
const context = reflectionCurrent.context;
const { Story } = defineMeta({
  title: "Blocks/ReflectionSettled",
  component: ReflectionSettled,
  args: { memory: settledChanged, timeZone: "UTC", context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="saved by project, each in its colour"><ReflectionSettled memory={settledMemory} timeZone="UTC" {context} /></Case>
    <Case label="without the month's context: one colour"><ReflectionSettled memory={settledMemory} timeZone="UTC" /></Case>
    <Case label="a project opened onto one of its records"><ReflectionSettled memory={settledMemory} timeZone="UTC" {context} opened={["project/storefront"]} /></Case>
    <Case label="replaced and withdrawn, closed"><ReflectionSettled memory={settledChanged} timeZone="UTC" {context} /></Case>
    <Case label="both quotes of a change, and a withdrawn record whose message is gone"><ReflectionSettled memory={settledChanged} timeZone="UTC" {context} opened={["change/0", "ended/0"]} /></Case>
    <Case label="one saved, more changes than shown"><ReflectionSettled memory={settledOne} timeZone="UTC" /></Case>
    <Case label="nothing saved, one withdrawn"><ReflectionSettled memory={{ ...settledOne, saved: 0, standing: 0, settled: [], changed_mind: [], changes: 0 }} timeZone="UTC" /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: ["change/0"] }} />
