<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionByMashy, reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionFooter from "./ReflectionFooter.svelte";

// What a reflection read and who wrote it, Refresh, and "Helpful?" kept locally.
const read = reflectionCurrent.context.read;
const onrefresh = () => undefined;
const { Story } = defineMeta({
  title: "Blocks/ReflectionFooter",
  component: ReflectionFooter,
  args: {
    read,
    writeup: reflectionCurrent.writeup,
    storageKey: "story.helpful.default",
    onrefresh,
  },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="written by the reader's agent"><ReflectionFooter {read} writeup={reflectionCurrent.writeup} storageKey="story.helpful.agent" {onrefresh} /></Case>
    <Case label="written by Mashy"><ReflectionFooter {read} writeup={reflectionByMashy.writeup} storageKey="story.helpful.mashy" {onrefresh} /></Case>
    <Case label="not written yet"><ReflectionFooter {read} writeup={null} storageKey="story.helpful.none" {onrefresh} /></Case>
    <Case label="SQL only, refreshing"><ReflectionFooter read={null} writeup={null} storageKey="story.helpful.sql" refreshing {onrefresh} /></Case>
  </Cases>
</Story>
