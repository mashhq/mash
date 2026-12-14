<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { parseResult } from "../lib/insights";
import { stableRead } from "../lib/queries";
import { type ReportPage, type ReportSection, readChart } from "../lib/reportDocuments";
import { onSeen } from "../lib/seen";
import { parseThemePresentation } from "../lib/themeControls";
import { parseThemeResult } from "../lib/themes";
import InsightResult from "./InsightResult.svelte";
import QueryError from "./QueryError.svelte";
import ReportAnalysisChart from "./ReportAnalysisChart.svelte";
import Skeleton from "./Skeleton.svelte";

let {
  page,
  section,
}: {
  page: ReportPage;
  section: Extract<ReportSection, { type: "chart" }>;
} = $props();
let seen = $state(false);
const result = createQuery(() => ({
  ...stableRead,
  enabled: seen,
  queryKey: [
    "insights",
    "report-chart",
    page.prepared.report.id,
    page.prepared.report.revision,
    page.prepared.scope_key,
    page.data.context.source_revision,
    section.id,
  ],
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const data = await readChart(page, section.id, signal);
    return "columns" in data
      ? { kind: "sql" as const, result: parseResult(data) }
      : { kind: "analysis" as const, result: parseThemeResult(data) };
  },
}));
</script>

<section class="card saved-chart" {@attach onSeen(() => seen = true)}>
  <header><h2>{section.definition.name}</h2><p>Saved chart · revision {section.chart_revision} · scoped to this report</p></header>
  <QueryError title="Could not read this report’s chart" query={result} />
  {#if result.data?.kind === "sql"}
    <InsightResult result={result.data.result} showLegend={section.definition.show_legend} />
  {:else if result.data?.kind === "analysis"}
    <ReportAnalysisChart result={result.data.result} presentation={parseThemePresentation(section.definition.analysis_presentation)} />
  {:else if result.isPending}<Skeleton rows={3} />{/if}
</section>

<style>
  .saved-chart, header { display: grid; gap: 12px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 16px; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
</style>
