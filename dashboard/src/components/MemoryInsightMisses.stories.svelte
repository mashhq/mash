<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { missChart } from "../lib/memoryInsights";
import { memoryFull } from "../stories/memoryInsightFixtures";
import MemoryInsightMisses from "./MemoryInsightMisses.svelte";

// "Recalls that came back empty" from made-up recalls: by project, one
// project's recalls listed, and the one line shown when there are none.
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightMisses",
  component: MemoryInsightMisses,
  args: { chart: missChart(memoryFull.misses), timeZone: "UTC" },
});
</script>

<Story name="Default" />
<Story name="A project's recalls" args={{ opened: "lantern" }} />
<Story name="None" args={{ chart: missChart([]) }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: "lantern" }} />
