<script lang="ts">
import { agentInfo } from "../lib/agents";
import { citedChats, sectionMethod } from "../lib/coverage";
import { contextFacts } from "../lib/reflectionFacts";
import { isWritten, type ReportPage } from "../lib/reportDocuments";
import AnnotateControl from "./AnnotateControl.svelte";
import ReflectionLeaned from "./ReflectionLeaned.svelte";
import ReflectionNumbers from "./ReflectionNumbers.svelte";
import ReflectionSettled from "./ReflectionSettled.svelte";
import ReportBuiltinChart from "./ReportBuiltinChart.svelte";
import ReportQuestion from "./ReportQuestion.svelte";
import ReportSavedChart from "./ReportSavedChart.svelte";
import ReportSectionWriter from "./ReportSectionWriter.svelte";
import SectionMethod from "./SectionMethod.svelte";

let { page, mashy, oncomplete }: { page: ReportPage; mashy: boolean; oncomplete: () => void } =
  $props();
const definition = $derived(page.prepared.report.definition);
const context = $derived(page.data.context);
const period = $derived(page.prepared.period);
const scopeLabels = $derived([
  ...(definition.scope.projects ?? []).map((project) => `Project: ${project}`),
  ...(definition.scope.agents ?? []).map((agent) => `Agent: ${agentInfo(agent).name}`),
  ...(definition.scope.exporters ?? []).map((exporter) => `Exporter: ${exporter}`),
  ...(definition.scope.nodes ?? []).map((node) => `Machine: ${node}`),
  ...(definition.scope.sources ?? []).map((source) => `Source: ${source}`),
  ...(definition.scope.exclude_subagents ? ["Subagents excluded"] : []),
]);
// A written section is a model's reading of the chats it cites; any other is
// counted or clustered from the report's chats.
const method = (section: (typeof definition.sections)[number]) => {
  if (section.type === "chart") return { method: "counted" as const, chats: context.read.chats };
  // A question's answer says how each of its parts was made.
  if (section.type === "question") return null;
  const kind = sectionMethod(section.kind);
  if (kind !== "written") return { method: kind, chats: context.read.chats };
  const saved = page.data.sections.find((item) => item.id === section.id)?.result?.saved;
  return saved ? { method: kind, chats: citedChats(saved.content) } : null;
};
const date = (value: string) =>
  new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: period.time_zone }).format(
    new Date(value),
  );
</script>

<article class="report-reader">
  <header><h1>{definition.name}</h1><p>{date(period.start)}–{date(new Date(Date.parse(period.end) - 1).toISOString())} · {period.time_zone.replaceAll("_", " ")}</p><p>{context.read.chats.toLocaleString()} chats in this report’s evidence.</p>
    <ul class="scope" aria-label="Report scope">{#each scopeLabels as label (label)}<li>{label}</li>{/each}</ul>
    {#each context.coverage.warnings as warning (warning)}<p>{warning}</p>{/each}
    <AnnotateControl target={{ report: { scope: definition.scope, period } }} />
  </header>
  <div class="sections">
    {#each definition.sections.filter(section => section.enabled) as section (section.id)}
      {@const made = method(section)}
      <div class="section" class:wide={section.width === "wide"}>
        {#if section.type === "chart"}
          <ReportSavedChart {page} {section} />
        {:else if section.type === "question"}
          {#key `${page.prepared.scope_key}:${section.period ?? "report"}`}
            <ReportQuestion {page} {section} {mashy} />
          {/key}
        {:else if isWritten(section.kind)}
          <ReportSectionWriter {page} id={section.id} kind={section.kind} result={page.data.sections.find(item => item.id === section.id)?.result ?? null} {mashy} {oncomplete} />
        {:else if section.kind === "numbers"}
          <ReflectionNumbers facts={contextFacts(context)} />
        {:else if section.kind === "activity" || section.kind === "chat_map"}
          <ReportBuiltinChart {page} id={section.id} kind={section.kind} />
        {:else if section.kind === "memories"}
          {#if context.memory}<ReflectionSettled memory={context.memory} {context} timeZone={period.time_zone} periodName="period" />{:else}<p class="empty">No memory evidence in this period.</p>{/if}
        {:else if section.kind === "leaned_on"}
          {#if context.memory?.leaned_on?.length}<ReflectionLeaned leaned={context.memory.leaned_on} periodName="period" />{:else}<p class="empty">No memory usage recorded in this period.</p>{/if}
        {/if}
        {#if made}<SectionMethod method={made.method} chats={made.chats} />{/if}
      </div>
    {/each}
  </div>
</article>

<style>
  .report-reader, header, .sections { display: grid; gap: 24px; min-width: 0; }
  header { gap: 8px; }
  h1 { margin: 0; color: var(--text-strong); font-size: 28px; line-height: 1.25; overflow-wrap: anywhere; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .section { display: grid; gap: 8px; min-width: 0; }
  .scope { display: flex; flex-wrap: wrap; gap: 6px; list-style: none; padding: 0; margin: 0; }
  .scope li { padding: 4px 8px; border: var(--border-outline); border-radius: var(--radius-4); color: var(--text-muted); font-size: 12px; overflow-wrap: anywhere; max-width: 100%; }
  .empty { padding: 20px; border: var(--border-outline); border-radius: var(--radius-4); }
  @media (min-width: 1100px) { .sections { grid-template-columns: repeat(2, minmax(0, 1fr)); align-items: start; } .wide { grid-column: 1 / -1; } }
</style>
