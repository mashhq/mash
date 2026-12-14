<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { parseResult } from "../lib/insights";
import { stableRead } from "../lib/queries";
import { activityPoints, hourTicks } from "../lib/reflectionCharts";
import { type ReportPage, readChart, sectionNames } from "../lib/reportDocuments";
import { onSeen } from "../lib/seen";
import { defaultThemePresentation } from "../lib/themeControls";
import { parseThemeResult } from "../lib/themes";
import ChartView from "./ChartView.svelte";
import QueryError from "./QueryError.svelte";
import ReportAnalysisChart from "./ReportAnalysisChart.svelte";
import Skeleton from "./Skeleton.svelte";

let { page, id, kind }: { page: ReportPage; id: string; kind: "activity" | "chat_map" } = $props();
let seen = $state(false);
const result = createQuery(() => ({
  ...stableRead,
  queryKey: [
    "insights",
    "report-chart",
    page.prepared.report.id,
    page.prepared.report.revision,
    page.prepared.scope_key,
    page.data.context.source_revision,
    id,
  ],
  enabled: seen,
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const data = await readChart(page, id, signal);
    return kind === "activity"
      ? { kind: "activity" as const, result: parseResult(data) }
      : { kind: "map" as const, result: parseThemeResult(data) };
  },
}));
</script>

<section class="card builtin-chart" {@attach onSeen(() => seen = true)}>
  <h2>{sectionNames[kind]}</h2>
  <QueryError title="Could not read this report’s chart" query={result} />
  {#if result.data?.kind === "activity"}
    <p>Prompts you typed, by weekday and hour, in {page.prepared.period.time_zone.replaceAll("_", " ")} time.</p>
    <ChartView title="Prompts by weekday and hour" points={activityPoints(result.data.result)} kind="heatmap" height={190} showLegend={false} ticks={hourTicks} />
  {:else if result.data?.kind === "map"}
    <ReportAnalysisChart result={result.data.result} presentation={defaultThemePresentation()} />
  {:else if result.isPending}<Skeleton rows={3} />{/if}
</section>

<style>
  .builtin-chart { display: grid; gap: 12px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 16px; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
</style>
