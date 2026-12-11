<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { themeCloudFixture, themeTerms } from "../demo/themeClouds";
import type { ChartSpec, Scalar } from "../lib/insights";
import { defaultThemePresentation, type ThemePresentation } from "../lib/themeControls";
import { cloudWords } from "../lib/wordcloud";
import { cloudPhrases } from "../stories/wordcloudFixture";
import { wordcloudPalette } from "../theme/wordcloud";
import WordCloud from "./WordCloud.svelte";

function words(
  terms: readonly { readonly term: string; readonly weight: number }[],
  presentation: ThemePresentation | null = null,
) {
  const chart = themeCloudFixture({ id: "topic-1", label: "Tests", terms: [...terms] });
  return cloudWords(
    chart.columns as { name: string }[],
    chart.rows as Scalar[][],
    chart.visualization as ChartSpec,
    presentation,
  );
}
const tests = words(themeTerms(0));
function phrases(longLabels = false) {
  return words(
    cloudPhrases.map((term, index) => ({
      term: longLabels ? `${term} ${"extended description ".repeat(12)}` : term,
      weight: (cloudPhrases.length - index) / cloudPhrases.length,
    })),
  );
}
const colored = words(themeTerms(0), {
  ...defaultThemePresentation(),
  wordcloud_color_mode: "multicolor",
  // A reader's own colour for one word; the stories take it from the palette.
  word_colors: [{ term: "tests", color: wordcloudPalette[5] ?? "" }],
});
const { Story } = defineMeta({
  title: "Blocks/WordCloud",
  component: WordCloud,
  args: { title: "Testing themes", words: tests },
});
</script>
<Story name="Word cloud" args={{ words: tests, title: "Testing themes", color: "var(--chart-3)", onselect: () => {} }} />
<Story name="Word colours" args={{ words: colored, title: "Testing themes" }} />
<Story name="Phrase cloud" args={{ words: phrases(), title: "Project themes", height: 330 }} />
<Story name="Phrase cloud phone" args={{ words: phrases(), title: "Project themes", height: 330 }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Thumbnail" args={{ words: tests.slice(0, 6), title: "Top six terms for Tests", height: 108, color: "var(--chart-2)" }} />
<Story name="Cloud packing fallback" args={{ words: phrases(true), title: "Extended theme labels", height: 330 }} />
<Story name="Word cloud unavailable" args={{ words: [], title: "Refresh theme weights" }} />
