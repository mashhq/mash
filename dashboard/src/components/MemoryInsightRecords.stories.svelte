<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { askedRecords } from "../lib/memoryInsights";
import { memoryFull } from "../stories/memoryInsightFixtures";
import MemoryInsightRecords from "./MemoryInsightRecords.svelte";

// The records behind a chart's mark, from made-up memory: plain, with how
// often each was asked for, and a list longer than it first shows.
const items = askedRecords(memoryFull);
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightRecords",
  component: MemoryInsightRecords,
  args: { title: "Saved in the week of Nov 30", items: items.slice(-3), timeZone: "UTC" },
});
</script>

<Story name="Default" />
<Story name="With reads" args={{ title: "Asked for in the last 30 days", items: items.slice(0, 5), reads: true }} />
<Story name="More than it lists" args={{ title: "Never asked for", items, limit: 4 }} />
