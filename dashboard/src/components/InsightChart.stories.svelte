<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import { parseVegaChart } from "../lib/vegaChart";
import { cloudPhrases } from "../stories/wordcloudFixture";
import InsightChart from "./InsightChart.svelte";

const cloud = parseVegaChart(
  themeCloudFixture({ id: "topic-1", label: "Tests", terms: themeTerms(0) }).vega,
);
function phraseCloud(longLabels = false) {
  return themeCloudFixture({
    id: "phrases",
    label: "Project themes",
    terms: cloudPhrases.map((term, index) => ({
      term: longLabels ? `${term} ${"extended description ".repeat(12)}` : term,
      weight: (cloudPhrases.length - index) / cloudPhrases.length,
    })),
  }).vega;
}
const { Story } = defineMeta({
  title: "Blocks/InsightChart",
  component: InsightChart,
  args: { title: "Testing themes", kind: "wordcloud", spec: cloud },
});
</script>
<Story name="Word cloud" args={{ kind: "wordcloud", spec: cloud, title: "Testing themes", accentIndex: 2 }} />
<Story name="Phrase cloud" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud()), title: "Project themes", height: 330 }} />
<Story name="Phrase cloud phone" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud()), title: "Project themes", height: 330 }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Cloud packing fallback" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud(true)), title: "Extended theme labels", height: 330 }} />
<Story name="Word cloud unavailable" args={{ kind: "wordcloud", spec: null, title: "Refresh theme weights" }} />
