<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { emptySources, reflectionPeriod, reflectionSources } from "../stories/reflectionFixtures";
import ReflectionTimeline from "./ReflectionTimeline.svelte";

// The month's phases of work, as the Project timeline tab builds them for the demo's month.
const { Story } = defineMeta({
  title: "Blocks/ReflectionTimeline",
  component: ReflectionTimeline,
  args: { period: reflectionPeriod, sources: reflectionSources, lazy: false },
});
</script>

<Story name="Phases by day" />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No phases" args={{ sources: emptySources }} />
<Story name="Waiting to be seen" args={{ lazy: true }} />
