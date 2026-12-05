<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import { chartPoints } from "../lib/insightChart";
import { parseVegaChart } from "../lib/vegaChart";
import { insightResult } from "../stories/fixtures";
import { cloudPhrases } from "../stories/wordcloudFixture";
import InsightChart from "./InsightChart.svelte";

const points = chartPoints(
  insightResult.columns.map((column) => column.name),
  insightResult.rows,
  { kind: "bar", x: "week", y: "conversations", series: "agent" },
);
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
  args: { title: "Conversations by week", points },
});
</script>
<Story name="Stacked activity" args={{ kind: "stacked_bar" }} />
<Story name="Grouped bars" args={{ kind: "bar" }} />
<Story name="Line" args={{ kind: "line" }} />
<Story name="Scatter" args={{ kind: "scatter" }} />
<Story name="Heatmap" args={{ kind: "heatmap" }} />
<Story name="Empty" args={{ points: [] }} />
<Story name="Evidence interaction" args={{ onselect: () => {} }} />
<Story name="Word cloud" args={{ kind: "wordcloud", spec: cloud, title: "Testing themes", accentIndex: 2 }} />
<Story name="Phrase cloud" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud()), title: "Project themes", height: 330 }} />
<Story name="Phrase cloud phone" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud()), title: "Project themes", height: 330 }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Cloud packing fallback" args={{ kind: "wordcloud", spec: parseVegaChart(phraseCloud(true)), title: "Extended theme labels", height: 330 }} />
<Story name="Word cloud unavailable" args={{ kind: "wordcloud", points: [], title: "Refresh theme weights" }} />
