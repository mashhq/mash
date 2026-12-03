<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { themeClusterResult, themeTopicResult } from "../stories/fixtures";
import ThemeResult from "./ThemeResult.svelte";

const { Story } = defineMeta({
  title: "Blocks/ThemeResult",
  component: ThemeResult,
  args: {
    result: themeTopicResult,
    scope: "local",
    busy: false,
    onback: () => {},
    onrefresh: () => {},
    onchange: () => {},
    onsave: () => {},
    onanalyse: () => {},
  },
});
</script>
<Story name="Recurring themes" />
<Story name="Related chats" args={{ result: themeClusterResult }} />
<Story name="Refreshing" args={{ busy: true }} />
<Story name="Partial coverage" args={{ result: { ...themeTopicResult, provenance: { ...themeTopicResult.provenance, sources: themeTopicResult.provenance.sources.map((source) => ({ ...source, coverage: "partial" })) } } }} />
<Story name="Sampled" args={{ result: { ...themeTopicResult, coverage: { ...themeTopicResult.coverage, sampled: true, sampled_out_units: 200 } } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
