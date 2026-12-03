<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { insightResult } from "../stories/fixtures";
import InsightResult from "./InsightResult.svelte";

const { Story } = defineMeta({
  title: "Blocks/InsightResult",
  component: InsightResult,
  args: { result: insightResult },
});
</script>
<Story name="Chart" />
<Story name="Hidden legend" args={{ showLegend: false }} />
<Story name="Table" args={{ result: { ...insightResult, visualization: null } }} />
<Story name="Empty" args={{ result: { ...insightResult, rows: [] } }} />
<Story name="Truncated" args={{ result: { ...insightResult, truncated: true } }} />
<Story name="Partial coverage" args={{ result: { ...insightResult, provenance: { ...insightResult.provenance, sources: insightResult.provenance.sources.map((source) => ({ ...source, coverage: "partial" as const })) } } }} />
