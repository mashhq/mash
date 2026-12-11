<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import {
  logCovering,
  logEmpty,
  logOff,
  logYoung,
  memoryFull,
  memoryNew,
  memoryNone,
  memoryNow,
  memoryUnread,
} from "../stories/memoryInsightFixtures";
import MemoryInsightView from "./MemoryInsightView.svelte";

// The Insights Memory tab from made-up memory: what it holds, what agents
// asked for, what has gone quiet and the recalls that found nothing, and how
// it reads when the usage log is young, empty or off.
const { Story } = defineMeta({
  title: "Blocks/MemoryInsightView",
  component: MemoryInsightView,
  args: { data: memoryFull, log: logCovering, timeZone: "UTC", now: memoryNow },
});
</script>

<Story name="Default" />
<Story name="A usage log nine days old" args={{ log: logYoung }} />
<Story name="A usage log with nothing in it yet" args={{ data: memoryUnread, log: logEmpty }} />
<Story name="The usage log is off" args={{ data: memoryUnread, log: logOff }} />
<Story name="Two records saved this week" args={{ data: memoryNew, log: logYoung }} />
<Story name="Nothing saved" args={{ data: memoryNone, log: null }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
