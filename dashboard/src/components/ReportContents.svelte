<script lang="ts">
import ArrowDownIcon from "phosphor-svelte/lib/ArrowDownIcon";
import ArrowUpIcon from "phosphor-svelte/lib/ArrowUpIcon";
import Icon from "$lib/components/Icon.svelte";
import { Checkbox } from "$lib/components/ui/checkbox";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  moveSection,
  type ReportDefinition,
  type ReportSection,
  sectionNames,
} from "../lib/reportDocuments";

let {
  definition,
  onchange,
}: {
  definition: ReportDefinition;
  onchange: (definition: ReportDefinition) => void;
} = $props();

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
        </div>
      </li>
    {/each}
  </ol>
</section>

<style>
  .contents, header { display: grid; gap: 8px; }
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
