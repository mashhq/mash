<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemeControls, defaultThemePresentation } from "../lib/themeControls";
import { themeAssignmentResult, themeTopicResult } from "../stories/fixtures";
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
<Story name="Semantic coverage and Python" args={{ result: themeAssignmentResult }} />
<Story name="Runtime notices removed" args={{ result: { ...themeTopicResult, preparation_changes: { ...themeTopicResult.preparation_changes, runtime_notices: 4 }, provenance: { ...themeTopicResult.provenance, request: { ...themeTopicResult.provenance.request, controls: { ...defaultThemeControls(), exclude_runtime_notices: true } } } } }} />
<Story name="Comparison" args={{ previous: { ...themeTopicResult, summaries: themeTopicResult.summaries.slice(0, 3) } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
