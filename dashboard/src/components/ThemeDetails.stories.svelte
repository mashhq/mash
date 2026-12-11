<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemeControls, defaultThemePresentation } from "../lib/themeControls";
import { themeAssignmentResult, themeClusterResult, themeTopicResult } from "../stories/fixtures";
import ThemeDetails from "./ThemeDetails.svelte";

const { Story } = defineMeta({
  title: "Blocks/ThemeDetails",
  component: ThemeDetails,
  args: {
    result: themeTopicResult,
    timeZone: "UTC",
    previous: null,
    presentation: defaultThemePresentation(),
    onclose: () => {},
  },
});
</script>
<Story name="Coverage and Python" />
<Story name="Semantic coverage and Python" args={{ result: themeAssignmentResult }} />
<Story name="Clustering and Python" args={{ result: themeClusterResult }} />
<Story name="Map needs more variation" args={{ result: { ...themeClusterResult, projection: { method: "umap", seed: 0, perplexity: null, fitted: false, reason: "insufficient_variation" } } }} />
<Story name="Runtime notices removed" args={{ result: { ...themeTopicResult, preparation_changes: { ...themeTopicResult.preparation_changes, runtime_notices: 4 }, provenance: { ...themeTopicResult.provenance, request: { ...themeTopicResult.provenance.request, controls: { ...defaultThemeControls(), exclude_runtime_notices: true } } } } }} />
<Story name="Comparison" args={{ previous: { ...themeTopicResult, summaries: themeTopicResult.summaries.slice(0, 3) } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
