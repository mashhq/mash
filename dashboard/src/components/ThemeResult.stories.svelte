<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { defaultThemePresentation } from "../lib/themeControls";
import { parseThemeResult } from "../lib/themes";
import { clusterSpreadFixture } from "../stories/clusterSpreadFixture";
import {
  themeAssignmentResult,
  themeCategoryResult,
  themeClusterResult,
  themeExcludedResult,
  themeTopicResult,
} from "../stories/fixtures";
import { wordcloudPalette } from "../theme/wordcloud";
import ThemeResult from "./ThemeResult.svelte";

const comparisonResult = {
  ...themeCategoryResult,
  provenance: {
    ...themeCategoryResult.provenance,
    request: {
      ...themeCategoryResult.provenance.request,
      selection: {
        start: "2026-11-01T00:00:00Z",
        projects: ["/home/demo/projects/agent-history-analysis-and-visualization"],
      },
    },
  },
  summaries: themeCategoryResult.summaries.map((summary, index) => ({
    ...summary,
    label: index === 0 ? "Search and indexing performance across multiple machines" : summary.label,
  })),
  memberships: Object.fromEntries(
    Object.entries(themeCategoryResult.memberships).map(([id, members]) => [
      id,
      members.map((member, index) => ({
        ...member,
        title:
          index === 0
            ? "Review the indexing performance and the remaining work before the next release. ".repeat(
                12,
              )
            : member.title,
      })),
    ]),
  ),
};

const unassignedMembers = (Object.values(themeAssignmentResult.all_memberships)[0] ?? []).map(
  (member) => ({ ...member, weight: null }),
);
const clusterSpreadResult = parseThemeResult(clusterSpreadFixture(Date.now()));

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
<Story name="Semantic themes" args={{ result: themeAssignmentResult }} />
<Story name="Semantic themes phone" args={{ result: themeAssignmentResult }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No semantic groups" args={{ result: { ...themeAssignmentResult, summaries: [], memberships: { unclassified: unassignedMembers }, coverage: { ...themeAssignmentResult.coverage, unclassified_units: unassignedMembers.length }, charts: {} } }} />
<Story name="No representative examples" args={{ result: { ...themeTopicResult, summaries: themeTopicResult.summaries.map((summary) => ({ ...summary, representative_units: [] })) } }} />
<Story name="Multicolor clouds" args={{ presentation: { ...defaultThemePresentation(), wordcloud_color_mode: "multicolor" } }} />
<Story name="Custom word colors" args={{ presentation: { ...defaultThemePresentation(), word_colors: [{ term: "tests", color: wordcloudPalette[1] ?? "" }, { term: "reliability", color: wordcloudPalette[2] ?? "" }] } }} />
<Story name="Related chats" args={{ result: themeClusterResult }} />
<Story name="Cluster spread comparison" args={{ result: clusterSpreadResult }} />
<Story name="Cluster spread comparison phone" args={{ result: clusterSpreadResult }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Renamed group" args={{ result: themeClusterResult, presentation: { ...defaultThemePresentation(), labels: [{ signature: themeClusterResult.summaries[0]?.signature ?? "", label: "Testing and reliability" }] } }} />
<Story name="Refreshing" args={{ busy: true }} />
<Story name="Partial coverage" args={{ result: { ...themeTopicResult, provenance: { ...themeTopicResult.provenance, sources: themeTopicResult.provenance.sources.map((source) => ({ ...source, coverage: "partial" })) } } }} />
<Story name="Sampled" args={{ result: { ...themeTopicResult, coverage: { ...themeTopicResult.coverage, sampled: true, sampled_out_units: 200 } } }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Saved without term weights" args={{ result: { ...themeTopicResult, charts: Object.fromEntries(Object.entries(themeTopicResult.charts).filter(([name]) => !name.startsWith("wordcloud:"))), summaries: themeTopicResult.summaries.map((summary) => ({ ...summary, terms: [] })) } }} />
<Story name="Related chats phone" args={{ result: themeClusterResult }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Named categories" args={{ result: themeCategoryResult }} />
<Story name="Category comparison phone" args={{ result: comparisonResult, previous: themeTopicResult }} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="No qualifying themes" args={{ result: themeExcludedResult }} />
<Story name="Excluded themes visible" args={{ result: themeExcludedResult, presentation: { ...defaultThemePresentation(), show_excluded: true } }} />
<Story name="Renamed theme" args={{ presentation: { ...defaultThemePresentation(), labels: [{ signature: themeTopicResult.summaries[0]?.signature ?? "", label: "Testing and reliability" }] } }} />
