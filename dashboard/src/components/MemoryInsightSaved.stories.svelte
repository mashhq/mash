<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { askedRecords, weekOf } from "../lib/memoryInsights";
import { memoryFull, memoryNew, memoryNow } from "../stories/memoryInsightFixtures";
import MemoryInsightSaved from "./MemoryInsightSaved.svelte";

// "Saved each week" from made-up memory: by project, by kind, and with a
// week chosen so its records are listed.
const items = askedRecords(memoryFull);
const lastWeek = weekOf(memoryNow - 7 * 86_400_000, "UTC");
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightSaved",
  component: MemoryInsightSaved,
  args: { items, timeZone: "UTC" },
});
</script>

<Story name="By project" />
<Story name="By kind" args={{ colour: "kind" }} />
<Story name="A week chosen" args={{ week: lastWeek }} />
<Story name="Two records" args={{ items: askedRecords(memoryNew) }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ week: lastWeek }} />
