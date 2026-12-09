<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionPeriod } from "../stories/reflectionFixtures";
import ReflectionWrite from "./ReflectionWrite.svelte";

// Asking for a month's written part: from Mashy when a model is set up, or
// from the reader's own agent with the plugin's command.
const period = reflectionPeriod;
const ongenerate = () => undefined;
const { Story } = defineMeta({
  title: "Blocks/ReflectionWrite",
  component: ReflectionWrite,
  args: { period, mashy: true, ongenerate },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={720}>
    <Case label="not written, Mashy configured"><ReflectionWrite {period} mashy {ongenerate} /></Case>
    <Case label="not written, no Mashy"><ReflectionWrite {period} mashy={false} {ongenerate} /></Case>
    <Case label="Mashy writing"><ReflectionWrite {period} mashy generating {ongenerate} /></Case>
    <Case label="Mashy's writeup refused"><ReflectionWrite {period} mashy failure="Mashy's reflection did not pass Mash's checks: topics[0].chats[0]: not a chat in this period. Nothing was saved." {ongenerate} /></Case>
    <Case label="history changed since it was written"><ReflectionWrite {period} mashy stale {ongenerate} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
