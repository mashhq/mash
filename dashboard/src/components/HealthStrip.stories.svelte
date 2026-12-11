<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { healthStates } from "../stories/health";
import Narrow from "../stories/Narrow.svelte";
import HealthStrip from "./HealthStrip.svelte";

// The overview's health: one line per part of Mash, a quiet mark for what is
// off on purpose, and a card under a line for each thing to do.
const { Story } = defineMeta({ title: "Blocks/HealthStrip", component: HealthStrip });
</script>

<Story name="All healthy" asChild>
  <Narrow width={620}><HealthStrip areas={healthStates.healthy} /></Narrow>
</Story>

<Story name="One problem" asChild>
  <Narrow width={620}><HealthStrip areas={healthStates.one} /></Narrow>
</Story>

<Story name="Several problems" asChild>
  <Narrow width={620}><HealthStrip areas={healthStates.several} /></Narrow>
</Story>

<Story name="On a phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} asChild>
  <HealthStrip areas={healthStates.healthy} />
</Story>
