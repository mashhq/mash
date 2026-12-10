<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { reflectionPeriod, reflectionSources } from "../stories/reflectionFixtures";
import ReflectionActivity from "./ReflectionActivity.svelte";

// When in the week the month's prompts were typed, from the demo's made-up month.
const { Story } = defineMeta({
  title: "Blocks/ReflectionActivity",
  component: ReflectionActivity,
  args: { period: reflectionPeriod, sources: reflectionSources, lazy: false },
});
</script>

<Story name="Weekday and hour" />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Waiting to be seen" args={{ lazy: true }} />
