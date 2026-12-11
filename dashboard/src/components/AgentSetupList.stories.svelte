<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { healthAnswers } from "../stories/health";
import Narrow from "../stories/Narrow.svelte";
import AgentSetupList from "./AgentSetupList.svelte";

// One machine's agent setup, read from its check: a line per ready agent, a
// card for each thing to do, and the checks behind Details.
const { Story } = defineMeta({
  title: "Blocks/AgentSetupList",
  component: AgentSetupList,
  args: { machineId: "laptop", enabled: true },
});
</script>

<Story name="All ready" asChild>
  <Narrow width={640}><AgentSetupList machineId="laptop" enabled /></Narrow>
</Story>

<Story name="One problem" parameters={{ data: { answers: healthAnswers.one } }} asChild>
  <Narrow width={640}><AgentSetupList machineId="laptop" enabled /></Narrow>
</Story>

<Story name="Several problems" parameters={{ data: { answers: healthAnswers.several } }} asChild>
  <Narrow width={640}><AgentSetupList machineId="laptop" enabled /></Narrow>
</Story>

<Story name="Details open" parameters={{ data: { answers: healthAnswers.one } }} asChild>
  <Narrow width={640}><AgentSetupList machineId="laptop" enabled detailsOpen /></Narrow>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} parameters={{ data: { answers: healthAnswers.several } }} asChild>
  <AgentSetupList machineId="laptop" enabled />
</Story>
