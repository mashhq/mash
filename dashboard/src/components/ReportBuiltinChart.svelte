<script lang="ts">
import { type ReportPage, sectionNames } from "../lib/reportDocuments";
import ReflectionActivity from "./ReflectionActivity.svelte";
import ReflectionMap from "./ReflectionMap.svelte";

let { page, id, kind }: { page: ReportPage; id: string; kind: "activity" | "chat_map" } = $props();
const period = $derived({
  start: page.prepared.period.start,
  end: page.prepared.period.end,
  timeZone: page.prepared.period.time_zone,
  label: page.prepared.report.definition.name,
  short: page.prepared.report.definition.name,
});
</script>

<section class="card builtin-chart" aria-label={sectionNames[kind]}>
  <h2>{sectionNames[kind]}</h2>
  {#if kind === "activity"}
    <ReflectionActivity {period} sources={null} report={{ page, sectionId: id }} />
  {:else}
    <ReflectionMap {period} sources={null} report={{ page, sectionId: id }} />
  {/if}
</section>

<style>
  .builtin-chart { display: grid; gap: 12px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 16px; }
</style>
