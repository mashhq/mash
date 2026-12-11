<script lang="ts">
import CalendarBlankIcon from "phosphor-svelte/lib/CalendarBlankIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agents } from "../lib/agents";
import type { InsightFilters } from "../lib/insightQueries";
import { type UsageQuestion, usageQuestions } from "../lib/usageQueries";
import { usagePeriod, validUsageDates } from "../lib/usageState";
import { zoneName } from "../lib/zoneDays";

let {
  question,
  filters,
  timeZone,
  projects = [],
  machines = [],
  onchange,
  onquestion,
  onreset,
}: {
  question: UsageQuestion;
  filters: InsightFilters;
  /** The home time zone the period's days are counted in. */
  timeZone: string;
  projects?: readonly string[];
  machines?: readonly string[];
  onchange: (filters: InsightFilters) => void;
  onquestion: (question: UsageQuestion) => void;
  onreset: () => void;
} = $props();
let open = $state(false);
let draft = $state<InsightFilters>({ since: "", until: "", project: "", agent: "", machine: "" });
const current = $derived(usageQuestions.find((item) => item.id === question));
const period = $derived(
  [7, 30, 90].find((days) => {
    const value = usagePeriod(days, timeZone);
    return value.since === filters.since && value.until === filters.until;
  }),
);
const selected = $derived(
  [
    {
      key: "agent" as const,
      label: Object.entries(agents).find(([id]) => id === filters.agent)?.[1].name ?? filters.agent,
    },
    { key: "machine" as const, label: filters.machine },
    { key: "project" as const, label: filters.project },
  ].filter((item) => item.label),
);
const projectOptions = $derived(
  [...new Set([...projects, filters.project].filter(Boolean))].sort(),
);
const machineOptions = $derived(
  [...new Set([...machines, filters.machine].filter(Boolean))].sort(),
);
function chooseQuestion(value: string): void {
  const item = usageQuestions.find((item) => item.id === value);
  if (item) onquestion(item.id);
}
function openFilters(): void {
  draft = { ...filters };
  open = true;
}
</script>

<div class="controls">
  <div class="question">
    <Select.Root type="single" value={question} onValueChange={chooseQuestion}>
      <Select.Trigger aria-label="Usage question">{current?.label ?? "Usage"}</Select.Trigger>
      <Select.Content>{#each usageQuestions as item (item.id)}<Select.Item value={item.id} label={item.label} />{/each}</Select.Content>
    </Select.Root>
  </div>
  <div class="period">
    <ToggleGroup.Root type="single" value={period ? String(period) : ""} onValueChange={(value) => { if (value) onchange({ ...filters, ...usagePeriod(Number(value), timeZone) }); }} aria-label="Usage period">
      {#each [7, 30, 90] as days (days)}<ToggleGroup.Item value={String(days)} aria-label={`Last ${days} days`}>{days} days</ToggleGroup.Item>{/each}
    </ToggleGroup.Root>
    <button class="btn" type="button" onclick={openFilters}><Icon icon={CalendarBlankIcon} size={16} />Filters</button>
  </div>
</div>
<div class="selection" aria-label="Current usage filters">
  <span>{filters.since} – {filters.until} · {zoneName(timeZone)}</span>
  {#each selected as item (item.key)}<button class="btn sm" type="button" aria-label={`Clear ${item.key} filter`} onclick={() => onchange({ ...filters, [item.key]: "" })}>{item.label}<Icon icon={XIcon} size={13} /></button>{/each}
  {#if selected.length || period !== 30}<button class="btn sm" type="button" onclick={onreset}>Reset filters</button>{/if}
</div>

<Dialog.Root bind:open>
  <Dialog.Content class="w-[min(520px,94vw)] max-h-[90vh] overflow-auto p-5" aria-describedby={undefined}>
    <header><Dialog.Title>Filter usage</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close filters"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
    <form onsubmit={(event) => { event.preventDefault(); if (validUsageDates(draft)) { onchange(draft); open = false; } }}>
      <div class="dates"><label>From<input type="date" required bind:value={draft.since} /></label><label>Through<input type="date" required min={draft.since} bind:value={draft.until} /></label></div>
      <p>{timeZone === "UTC" ? "Dates use UTC." : `Dates are in ${zoneName(timeZone)}, the home time zone in Settings.`}</p>
      <label>Agent<Select.Root type="single" bind:value={draft.agent}><Select.Trigger aria-label="Usage agent">{Object.entries(agents).find(([id]) => id === draft.agent)?.[1].name ?? "All agents"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="" label="All agents" />{#each Object.entries(agents) as [id, info] (id)}<Select.Item value={id} label={info.name} />{/each}</Select.Content></Select.Root></label>
      <label>Machine<Select.Root type="single" bind:value={draft.machine}><Select.Trigger aria-label="Usage machine">{draft.machine || "All machines"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="" label="All machines" />{#each machineOptions as item (item)}<Select.Item value={item} label={item} />{/each}</Select.Content></Select.Root></label>
      <label>Project<Select.Root type="single" bind:value={draft.project}><Select.Trigger aria-label="Usage project">{draft.project || "All projects"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="" label="All projects" />{#each projectOptions as item (item)}<Select.Item value={item} label={item} />{/each}</Select.Content></Select.Root></label>
      <button class="btn primary" type="submit" disabled={!validUsageDates(draft)}>Apply filters</button>
    </form>
  </Dialog.Content>
</Dialog.Root>

<style>
  .controls, .period, .selection, header { display: flex; align-items: center; flex-wrap: wrap; gap: 12px; }
  .controls, header { justify-content: space-between; }
  .question { width: min(100%, 300px); }
  .selection { margin-top: 10px; font-size: 12px; color: var(--text-muted); }
  .selection button { max-width: 100%; overflow-wrap: anywhere; }
  form { display: grid; gap: 16px; margin-top: 20px; }
  label { display: grid; gap: 6px; color: var(--text-muted); font-size: 12px; min-width: 0; }
  .dates { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; }
  input { width: 100%; min-width: 0; padding: 10px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); font: inherit; }
  p { color: var(--text-muted); font-size: 12px; margin: 0; }
  @media (max-width: 600px) { .question { width: 100%; } .period { width: 100%; justify-content: space-between; } }
</style>
