<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import {
  emptySources,
  reflectionMapTopics,
  reflectionPeriod,
  reflectionSources,
} from "../stories/reflectionFixtures";
import ReflectionMap from "./ReflectionMap.svelte";

// The month's chats on the map of related chats: by the writeup's topics once
// it is written, by the groups the map found before.
const { Story } = defineMeta({
  title: "Blocks/ReflectionMap",
  component: ReflectionMap,
  args: {
    period: reflectionPeriod,
    sources: reflectionSources,
    topics: reflectionMapTopics,
    lazy: false,
  },
});
</script>

<Story name="Coloured by topic" />
<Story name="Before the month is written" args={{ topics: null }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No chats" args={{ sources: emptySources }} />
<Story name="Waiting to be seen" args={{ lazy: true }} />
