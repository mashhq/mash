<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { stableRead } from "../lib/queries";
import { type ReportPage, readChart, sectionNames } from "../lib/reportDocuments";
import { onSeen } from "../lib/seen";
import { defaultThemePresentation } from "../lib/themeControls";
import { parseThemeResult } from "../lib/themes";
import QueryError from "./QueryError.svelte";
import ReflectionActivity from "./ReflectionActivity.svelte";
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
  enabled: seen && kind === "chat_map",
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const data = await readChart(page, id, signal);
    return parseThemeResult(data);
  },
}));
</script>

<section class="card builtin-chart" {@attach onSeen(() => seen = true)}>
  <h2>{sectionNames[kind]}</h2>
  {#if kind === "activity"}
    <ReflectionActivity period={{ start: page.prepared.period.start, end: page.prepared.period.end, timeZone: page.prepared.period.time_zone, label: page.prepared.report.definition.name, short: page.prepared.report.definition.name }} sources={null} report={{ page, sectionId: id }} />
  {:else}
    <QueryError title="Could not read this report’s chart" query={result} />
    {#if result.data}
      <ReportAnalysisChart result={result.data} presentation={defaultThemePresentation()} />
    {:else if result.isPending}<Skeleton rows={3} />{/if}
  {/if}
</section>

<style>
  .builtin-chart { display: grid; gap: 12px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 16px; }
</style>
