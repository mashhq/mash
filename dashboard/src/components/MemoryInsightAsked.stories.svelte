<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { askedChart } from "../lib/memoryInsights";
import { memoryFull, memoryUnread } from "../stories/memoryInsightFixtures";
import MemoryInsightAsked from "./MemoryInsightAsked.svelte";

// "What agents asked for" from made-up reads: the records asked for most by
// agent, one opened, the ones never asked for, and a log nobody has read from.
const chart = askedChart(memoryFull);
const first = chart.top[0]?.record.key ?? null;
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightAsked",
  component: MemoryInsightAsked,
  args: { chart, timeZone: "UTC" },
});
</script>

<Story name="Default" />
<Story name="A record opened" args={{ opened: first }} />
<Story name="Never asked for, listed" args={{ opened: "never" }} />
<Story name="Nothing asked for yet" args={{ chart: askedChart(memoryUnread) }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: first }} />
