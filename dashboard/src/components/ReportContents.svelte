<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import ArrowDownIcon from "phosphor-svelte/lib/ArrowDownIcon";
import ArrowUpIcon from "phosphor-svelte/lib/ArrowUpIcon";
import Icon from "$lib/components/Icon.svelte";
import { Checkbox } from "$lib/components/ui/checkbox";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { stableRead } from "../lib/queries";
import {
  insertChart,
  moveSection,
  type ReportDefinition,
  type ReportSection,
  savedCharts,
  sectionNames,
} from "../lib/reportDocuments";
import QueryError from "./QueryError.svelte";

let {
  definition,
  onchange,
}: {
  definition: ReportDefinition;
  onchange: (definition: ReportDefinition) => void;
} = $props();
const charts = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "report-chart-definitions"],
  queryFn: ({ signal }: { signal: AbortSignal }) => savedCharts(signal),
}));
let chosen = $state("");
const selected = $derived(charts.data?.find((chart) => chart.id === chosen));

function update(id: string, change: Pick<ReportSection, "enabled" | "width">) {
  onchange({
    ...definition,
    sections: definition.sections.map((section) =>
      section.id === id ? { ...section, ...change } : section,
    ),
  });
}
const name = (section: ReportSection) =>
  section.type === "builtin" ? sectionNames[section.kind] : section.definition.name;
</script>

<section class="contents" aria-labelledby="report-contents-heading">
  <header><h2 id="report-contents-heading">Contents</h2><p>Choose sections and their reading order. These changes do not generate text.</p></header>
  <ol>
    {#each definition.sections as section, index (section.id)}
      <li class:excluded={!section.enabled}>
        <label><Checkbox checked={section.enabled} onCheckedChange={(enabled) => update(section.id, { enabled, width: section.width })} /><span>{name(section)}{#if section.type === "chart"}<small>Saved chart · revision {section.chart_revision}</small>{/if}</span></label>
        <div class="controls">
          <ToggleGroup.Root type="single" value={section.width} aria-label={`Width of ${name(section)}`} onValueChange={(width) => { if (width === "normal" || width === "wide") update(section.id, { enabled: section.enabled, width }); }}>
            <ToggleGroup.Item value="normal">Normal</ToggleGroup.Item>
            <ToggleGroup.Item value="wide">Wide</ToggleGroup.Item>
          </ToggleGroup.Root>
          <button type="button" class="btn-icon" aria-label={`Move ${name(section)} up`} disabled={index === 0} onclick={() => onchange(moveSection(definition, section.id, -1))}><Icon icon={ArrowUpIcon} size={16} /></button>
          <button type="button" class="btn-icon" aria-label={`Move ${name(section)} down`} disabled={index === definition.sections.length - 1} onclick={() => onchange(moveSection(definition, section.id, 1))}><Icon icon={ArrowDownIcon} size={16} /></button>
          {#if section.type === "chart"}<button type="button" class="btn" disabled={definition.sections.length === 1} aria-label={`Remove ${name(section)} from report`} onclick={() => onchange({ ...definition, sections: definition.sections.filter(item => item.id !== section.id) })}>Remove</button>{/if}
        </div>
      </li>
    {/each}
  </ol>
  <div class="chart-picker">
    <Select.Root type="single" bind:value={chosen}>
      <Select.Trigger aria-label="Saved chart to insert">{selected?.definition.name ?? "Choose a saved chart"}</Select.Trigger>
      <Select.Content>{#each charts.data ?? [] as chart (chart.id)}<Select.Item value={chart.id} label={chart.definition.name} />{/each}</Select.Content>
    </Select.Root>
    <button class="btn" type="button" disabled={!selected || definition.sections.length >= 40} onclick={() => { if (selected) onchange(insertChart(definition, selected)); }}>Insert chart</button>
    <p>The report keeps this chart definition and runs it within the report’s scope. Changes to the original chart do not change this copy.</p>
    <QueryError title="Could not list saved charts" query={charts} />
    {#if charts.data?.length === 0}<p>Save a chart in Explore or Themes to insert it here.</p>{/if}
  </div>
</section>

<style>
  .contents, header, .chart-picker { display: grid; gap: 8px; }
  h2, p { margin: 0; }
  h2 { color: var(--text-strong); font-size: 15px; }
  p, small { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  ol { list-style: none; margin: 0; padding: 0; }
  li { display: grid; gap: 10px; padding: 12px 0; border-bottom: var(--border-divider); }
  label { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  label span { display: grid; gap: 3px; overflow-wrap: anywhere; }
  .excluded label span { color: var(--text-faint); }
  .controls { display: flex; align-items: center; gap: 6px; }
</style>
