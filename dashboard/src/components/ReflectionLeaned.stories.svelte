<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { settledMemory } from "../stories/reflectionFixtures";
import ReflectionLeaned from "./ReflectionLeaned.svelte";

// "What agents leaned on": the memory agents asked for most in a month, from
// the demo's made-up records and counts.
const leaned = settledMemory.leaned_on ?? [];
const { Story } = defineMeta({
  title: "Blocks/ReflectionLeaned",
  component: ReflectionLeaned,
  args: { leaned },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={640}>
    <Case label="the three asked for most"><ReflectionLeaned {leaned} /></Case>
    <Case label="one record, asked once by a program that named no agent, its message gone">
      <ReflectionLeaned leaned={leaned.slice(0, 1).map((item) => ({ ...item, asked: 1, agents: [], record: { ...item.record, evidence: null, project: null } }))} />
    </Case>
  </Cases>
</Story>

<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
