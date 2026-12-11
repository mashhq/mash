<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import ReflectionIndex from "./ReflectionIndex.svelte";

// The row of the month's sections under its heading: all of them for a
// written month, fewer when the writer left some out.
const all = [
  { id: "reflection-worked", label: "Worked on" },
  { id: "reflection-priorities", label: "Priorities" },
  { id: "reflection-well", label: "Where you work well" },
  { id: "reflection-habits", label: "Habits" },
  { id: "reflection-friction", label: "Friction" },
  { id: "reflection-asks", label: "Keep asking" },
  { id: "reflection-questions", label: "Reflect" },
  { id: "reflection-pattern", label: "Time" },
];
const few = all.filter((section) => !["reflection-asks", "reflection-habits"].includes(section.id));
const { Story } = defineMeta({
  title: "Blocks/ReflectionIndex",
  component: ReflectionIndex,
  args: { sections: all },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="every section"><ReflectionIndex sections={all} /></Case>
    <Case label="a month without repeats or habits"><ReflectionIndex sections={few} /></Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
