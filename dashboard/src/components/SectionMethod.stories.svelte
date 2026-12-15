<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import SectionMethod from "./SectionMethod.svelte";

// The label under each report section saying how it was made.
const partial = [
  { field: "sessions", chats: 412, current: 380, stale: 0, missing: 32, excluded: 0, failed: 0 },
];
const { Story } = defineMeta({
  title: "Blocks/SectionMethod",
  component: SectionMethod,
  args: { method: "counted", chats: 412 },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={480}>
    <Case label="counted"><SectionMethod method="counted" chats={412} /></Case>
    <Case label="clustered"><SectionMethod method="clustered" chats={412} /></Case>
    <Case label="written, citing one chat"><SectionMethod method="written" chats={1} /></Case>
    <Case label="written, citing none"><SectionMethod method="written" chats={0} /></Case>
    <Case label="counted, coverage incomplete"><SectionMethod method="counted" chats={412} coverage={partial} /></Case>
  </Cases>
</Story>
