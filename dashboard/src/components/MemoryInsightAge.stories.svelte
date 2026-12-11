<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { ageBins } from "../lib/memoryInsights";
import {
  logCovering,
  logYoung,
  memoryFull,
  memoryNone,
  memoryNow,
} from "../stories/memoryInsightFixtures";
import MemoryInsightAge from "./MemoryInsightAge.svelte";

// "Since an agent last asked" from made-up memory: with a usage log that
// covers 90 days, so quiet records are named and lead to the review queue,
// and with a young log, where an old unread record is only "older than the log".
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightAge",
  component: MemoryInsightAge,
  args: { bins: ageBins(memoryFull, logCovering, memoryNow), timeZone: "UTC" },
});
</script>

<Story name="Default" />
<Story name="Quiet records listed" args={{ opened: "quiet" }} />
<Story name="A young usage log" args={{ bins: ageBins(memoryFull, logYoung, memoryNow), opened: "untold" }} />
<Story name="No record in use" args={{ bins: ageBins(memoryNone, logCovering, memoryNow) }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} args={{ opened: "quiet" }} />
