<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { distributionResults, insightResult } from "../stories/fixtures";
import InsightResult from "./InsightResult.svelte";

const { Story } = defineMeta({
  title: "Blocks/InsightResult",
  component: InsightResult,
  args: { result: insightResult },
});
</script>
<Story name="Histogram result" args={{ result: distributionResults.histogram, onsave: () => {} }} />
<Story name="Pie result" args={{ result: distributionResults.pie, onsave: () => {} }} />
<Story name="Horizontal result" args={{ result: distributionResults.horizontal, onsave: () => {} }} />
<Story name="Chart" />
<Story name="Hidden legend" args={{ showLegend: false }} />
<Story name="Table" args={{ result: { ...insightResult, visualization: null } }} />
<Story name="Empty" args={{ result: { ...insightResult, rows: [] } }} />
<Story name="Truncated" args={{ result: { ...insightResult, truncated: true } }} />
<Story name="Partial coverage" args={{ result: { ...insightResult, provenance: { ...insightResult.provenance, sources: insightResult.provenance.sources.map((source) => ({ ...source, coverage: "partial" as const })) } } }} />
