<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { emptySources, reflectionPeriod, reflectionSources } from "../stories/reflectionFixtures";
import ReflectionMap from "./ReflectionMap.svelte";

const { Story } = defineMeta({
  title: "Blocks/ReflectionMap",
  component: ReflectionMap,
  args: {
    period: reflectionPeriod,
    sources: reflectionSources,
    lazy: false,
  },
});
</script>

<Story name="Stored topics" />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No chats" args={{ sources: emptySources }} />
<Story name="Waiting to be seen" args={{ lazy: true }} />
