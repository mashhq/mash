<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { themeTopicResult } from "../stories/fixtures";
import ThemeDetails from "./ThemeDetails.svelte";

const { Story } = defineMeta({
  title: "Blocks/ThemeDetails",
  component: ThemeDetails,
  args: {
    result: themeTopicResult,
    previous: null,
    scope: "local",
    presentation: defaultThemePresentation(),
    onclose: () => {},
  },
});
</script>
<Story name="Coverage and Python" />
<Story name="Comparison" args={{ previous: { ...themeTopicResult, summaries: themeTopicResult.summaries.slice(0, 3) } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
