<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemeControls, defaultThemePresentation } from "../lib/themeControls";
import { themeTopicResult } from "../stories/fixtures";
import { wordcloudPalette } from "../theme/wordcloud";
import ThemeSettings from "./ThemeSettings.svelte";

const options = {
  ...themeTopicResult.provenance.request,
  controls: {
    ...defaultThemeControls(),
    exclude_subagents: true,
    qualification: { min_units: 1, min_chats: 3, min_days: 2, min_projects: 1, min_weight: 0.2 },
    focus: { description: "Improving search and indexing performance", min_similarity: 0.35 },
    categories: [
      {
        id: "search",
        name: "Search and indexing",
        description: "Improving retrieval, embedding inference and index performance",
        examples: ["Reducing the time to refresh an index"],
      },
    ],
  },
};
const { Story } = defineMeta({
  title: "Blocks/ThemeSettings",
  component: ThemeSettings,
  args: { options, presentation: defaultThemePresentation(), onapply: () => {}, onclose: () => {} },
});
</script>
<Story name="Overview" />
<Story name="Input" args={{ initialSection: "input" }} />
<Story name="Runtime notices" args={{ initialSection: "input", options: { ...options, controls: { ...options.controls, exclude_runtime_notices: true } } }} />
<Story name="Input phone" args={{ initialSection: "input" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Focus" args={{ initialSection: "focus" }} />
<Story name="Words and paths" args={{ initialSection: "words" }} />
<Story name="Qualification" args={{ initialSection: "qualification", options: { ...options, controls: { ...options.controls, categories: [] } } }} />
<Story name="Timeline thresholds" args={{ initialSection: "phases", options: { ...options, unit: "turn", timeline: { interval: "day", min_share: 0.02, min_units: 2 } } }} />
<Story name="Timeline settings" args={{ options: { ...options, unit: "turn", timeline: { interval: "day", min_share: 0.15, min_units: 1 } } }} />
<Story name="One chat qualification" args={{ initialSection: "qualification", options: { ...options, unit: "turn", selection: { chats: [{ source_id: "demo-laptop", chat_id: "release-0-2" }] }, controls: { ...options.controls, categories: [], qualification: { min_units: 1, min_chats: 1, min_days: 0, min_projects: 0, min_weight: 0.2 } } } }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Older saved qualification" args={{ initialSection: "qualification", options: { ...options, controls: defaultThemeControls() } }} />
<Story name="Categories" args={{ initialSection: "categories" }} />
<Story name="Method" args={{ initialSection: "method", options: { ...options, action: "clusters", controls: { ...options.controls, categories: [] } } }} />
<Story name="Semantic clustering" args={{ initialSection: "method", options: { ...options, action: "clusters", controls: { ...options.controls, categories: [], cluster_algorithm: "semantic", projection: "umap" } } }} />
<Story name="Semantic clustering phone" args={{ initialSection: "method", options: { ...options, action: "clusters", controls: { ...options.controls, categories: [], cluster_algorithm: "semantic", projection: "umap" } } }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Semantic method phone" args={{ initialSection: "method", options: { ...options, topic_count: "auto", controls: { ...options.controls, categories: [], topic_algorithm: "bertopic" } } }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Semantic fixed count" args={{ initialSection: "method", options: { ...options, topic_count: 2, controls: { ...options.controls, categories: [], topic_algorithm: "bertopic" } } }} />
<Story name="Semantic qualification" args={{ initialSection: "qualification", options: { ...options, topic_count: "auto", controls: { ...options.controls, categories: [], topic_algorithm: "bertopic" } } }} />
<Story name="Display" args={{ initialSection: "display" }} />
<Story name="Word colors" args={{ initialSection: "display", presentation: { ...defaultThemePresentation(), wordcloud_color_mode: "multicolor", word_colors: [{ term: "tests", color: wordcloudPalette[1] ?? "" }] } }} />
<Story name="Word colors phone" args={{ initialSection: "display", presentation: { ...defaultThemePresentation(), wordcloud_color_mode: "multicolor", word_colors: [{ term: "tests", color: wordcloudPalette[1] ?? "" }] } }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Phone" args={{ initialSection: "categories" }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
