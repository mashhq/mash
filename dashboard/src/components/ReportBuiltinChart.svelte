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
const topics = $derived.by(() => {
  const section = page.prepared.report.definition.sections.find(
    (section) => section.enabled && section.type === "builtin" && section.kind === "topics",
  );
  const result = page.data.sections.find((item) => item.id === section?.id)?.result;
  const content = result?.saved.content;
  // A stale topic assignment must not colour today's chart as if it were current.
  return result?.state === "current" && content?.kind === "topics"
    ? [...content.topics].sort((a, b) => (b.share ?? -1) - (a.share ?? -1))
    : null;
});
</script>

<section class="card builtin-chart" aria-label={sectionNames[kind]}>
  <h2>{sectionNames[kind]}</h2>
  {#if kind === "activity"}
    <ReflectionActivity {period} sources={null} report={{ page, sectionId: id }} />
  {:else}
    <ReflectionMap {period} sources={null} {topics} report={{ page, sectionId: id }} />
  {/if}
</section>

<style>
  .builtin-chart { display: grid; gap: 12px; min-width: 0; }
  h2 { margin: 0; color: var(--text-strong); font-size: 16px; }
</style>
