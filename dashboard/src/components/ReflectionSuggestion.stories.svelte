<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import Case from "../stories/Case.svelte";
import Cases from "../stories/Cases.svelte";
import { reflectionCurrent } from "../stories/reflectionFixtures";
import ReflectionSuggestion from "./ReflectionSuggestion.svelte";

// "One thing to try", its evidence, and sheets that hand each action to an agent.
const context = reflectionCurrent.context;
const suggestion = reflectionCurrent.writeup?.suggestion ?? {
  title: "",
  detail: "",
  evidence: [],
  actions: [],
};
const { Story } = defineMeta({
  title: "Blocks/ReflectionSuggestion",
  component: ReflectionSuggestion,
  args: { suggestion, context },
});
</script>

<Story name="Default" />

<Story name="States" asChild>
  <Cases width={560}>
    <Case label="actions"><ReflectionSuggestion {suggestion} {context} /></Case>
    <Case label="evidence open"><ReflectionSuggestion {suggestion} {context} showEvidence /></Case>
    <Case label="no actions offered"><ReflectionSuggestion suggestion={{ ...suggestion, actions: [] }} {context} /></Case>
  </Cases>
</Story>

<Story name="Save memory sheet" tags={["screen"]} args={{ sheetIndex: 0 }} />
<Story name="Draft skill sheet" tags={["screen"]} args={{ sheetIndex: 1 }} />
<Story name="AGENTS.md sheet" tags={["screen"]} args={{ sheetIndex: 2 }} />
<Story name="Sheet phone" tags={["phone", "screen"]} globals={{ viewport: { value: "phone" } }} args={{ sheetIndex: 2 }} />
