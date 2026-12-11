<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionFriction from "./ReflectionFriction.svelte";

// "Friction and fixes": each item with its messages and a fix whose actions
// open a sheet that hands them to an agent.
const context = reflectionCurrent.context;
const frictions = reflectionCurrent.writeup?.frictions ?? [];
// Without a decision service the month carries no friction counts.
const uncounted = { ...context, friction: null, friction_unmeasured: "not_scored" as const };
const { Story } = defineMeta({
  title: "Blocks/ReflectionFriction",
  component: ReflectionFriction,
  args: { frictions, context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="fixes with and without actions"><ReflectionFriction {frictions} {context} /></Case>
    <Case label="first opened onto its messages"><ReflectionFriction {frictions} {context} opened={[0]} /></Case>
    <Case label="written before icons, with no model to match them: the section's plain glyph"><ReflectionFriction frictions={frictions.map((item) => ({ ...item, icon: null, fix: { ...item.fix, icon: null } }))} {context} /></Case>
    <Case label="one item"><ReflectionFriction frictions={frictions.slice(1, 2)} {context} /></Case>
    <Case label="not counted: no decision service"><ReflectionFriction {frictions} context={uncounted} /></Case>
  </Cases>
</Story>

<Story name="Save memory sheet" tags={["screen"]} args={{ sheetAt: [0, 0] }} />
<Story name="Draft skill sheet" tags={["screen"]} args={{ sheetAt: [0, 1] }} />
<Story name="AGENTS.md sheet" tags={["screen"]} args={{ sheetAt: [0, 2] }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: [0] }} />
