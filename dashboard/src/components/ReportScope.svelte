<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import { Checkbox } from "$lib/components/ui/checkbox";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agentInfo } from "../lib/agents";
import { topicChoices, topicList } from "../lib/annotations";
import { stableRead } from "../lib/queries";
import type { ReportDefinition } from "../lib/reportDocuments";
import { timeZoneChoices } from "../lib/settings";
import { themeCatalog } from "../lib/themes";
import QueryError from "./QueryError.svelte";

let {
  definition,
  onchange,
}: {
  definition: ReportDefinition;
  onchange: (definition: ReportDefinition) => void;
} = $props();
const catalog = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "theme-chats"],
  queryFn: ({ signal }: { signal: AbortSignal }) => themeCatalog(signal),
}));
// The group's topics, once annotation runs grouped any.
const topics = createQuery(() => ({
  ...stableRead,
  queryKey: ["topics"],
  queryFn: ({ signal }: { signal: AbortSignal }) => topicList(signal),
}));
const topicLabels = $derived(
  new Map(topicChoices(topics.data?.topics ?? []).map((topic) => [topic.id, topic.label])),
);
// The subjects the group's choices were merged into, most named first.
const subjectLabels = $derived(
  new Map(
    (topics.data?.subjects ?? []).map((subject) => [
      subject.id,
      subject.title ?? "Unnamed subject",
    ]),
  ),
);
const providers = [
  "claude-code",
  "codex",
  "opencode",
  "copilot",
  "cursor",
  "antigravity",
  "custom",
] as const;
const projects = $derived(
  [
    ...new Set([
      ...(definition.scope.projects ?? []),
      ...(catalog.data?.chats ?? []).flatMap((chat) => (chat.project ? [chat.project] : [])),
    ]),
  ].sort(),
);
const exporters = $derived(
  [
    ...new Set([
      ...(definition.scope.exporters ?? []),
      ...(catalog.data?.chats ?? []).flatMap((chat) =>
        chat.agent.startsWith("custom:") ? [chat.agent.slice(7)] : [],
      ),
    ]),
  ].sort(),
);
const machines = $derived(
  [
    ...new Set([
      ...(definition.scope.nodes ?? []),
      ...(catalog.data?.sources ?? []).map((source) => source.node),
    ]),
  ].sort(),
);

function scope(change: Partial<ReportDefinition["scope"]>) {
  onchange({ ...definition, scope: { ...definition.scope, ...change } });
}
function period(next: ReportDefinition["period"]) {
  onchange({ ...definition, period: next });
}
</script>

<section class="scope" aria-labelledby="report-scope-heading">
  <h2 id="report-scope-heading">Scope</h2>
  <div class="dates">
    <ToggleGroup.Root type="single" value={definition.period.mode} aria-label="Report period" onValueChange={(mode) => {
      if (mode === definition.period.mode) return;
      if (mode === "month") period({ mode: "month", month: null, offset: -1 });
      else if (mode === "rolling") period({ mode: "rolling", days: 30 });
      else if (mode === "fixed") period({ mode: "fixed", start: "", through: "" });
    }}>
      <ToggleGroup.Item value="month">Month</ToggleGroup.Item>
      <ToggleGroup.Item value="fixed">Dates</ToggleGroup.Item>
      <ToggleGroup.Item value="rolling">Rolling</ToggleGroup.Item>
    </ToggleGroup.Root>
    {#if definition.period.mode === "month"}
      <label>Calendar month<input type="month" value={definition.period.month?.slice(0, 7) ?? ""} oninput={(event) => period({ mode: "month", offset: -1, month: event.currentTarget.value ? `${event.currentTarget.value}-01` : null })} /><small>Leave empty for the last complete calendar month.</small></label>
    {:else if definition.period.mode === "fixed"}
      <label>From<input required type="date" value={definition.period.start} oninput={(event) => { if (definition.period.mode === "fixed") period({ ...definition.period, start: event.currentTarget.value }); }} /></label>
      <label>Through<input required type="date" min={definition.period.start} value={definition.period.through} oninput={(event) => { if (definition.period.mode === "fixed") period({ ...definition.period, through: event.currentTarget.value }); }} /><small>Includes this whole day in the report’s time zone.</small></label>
    {:else}
      <label>Days<input required type="number" min="1" max="366" value={definition.period.days} oninput={(event) => period({ mode: "rolling", days: event.currentTarget.valueAsNumber })} /></label>
    {/if}
    <label>Time zone<input required list="report-time-zones" value={definition.time_zone} oninput={(event) => onchange({ ...definition, time_zone: event.currentTarget.value })} /></label>
    <datalist id="report-time-zones">{#each timeZoneChoices(definition.time_zone) as zone (zone)}<option value={zone}></option>{/each}</datalist>
  </div>
  <QueryError title="Could not list scope choices" query={catalog} />
  {#if catalog.data?.truncated}<p>These choices come from a limited chat catalogue. Existing selections are kept.</p>{/if}
  {#each [{ key: "projects", name: "Projects", choices: projects }, { key: "exporters", name: "Custom agents / exporters", choices: exporters }, { key: "nodes", name: "Machines", choices: machines }] as filter (filter.key)}
    {@const field = filter.key as "projects" | "exporters" | "nodes"}
    <div class="filter">
      <label>{filter.name}<Select.Root type="multiple" value={definition.scope[field] ?? []} onValueChange={(values) => scope({ [field]: values.length ? values : null })}>
        <Select.Trigger aria-label={filter.name}>{definition.scope[field]?.length ? `${definition.scope[field]?.length} selected` : "All"}</Select.Trigger>
        <Select.Content>{#each filter.choices as value (value)}<Select.Item {value} label={value} />{/each}</Select.Content>
      </Select.Root></label>
      {#if definition.scope[field]?.length}<small>{definition.scope[field]?.join(", ")}</small><button type="button" class="btn" onclick={() => scope({ [field]: null })}>Use all {filter.name.toLowerCase()}</button>{/if}
    </div>
  {/each}
  <div class="filter">
    <label>Agent types<Select.Root type="multiple" value={definition.scope.agents ?? []} onValueChange={(values) => {
      const selected = providers.filter(provider => values.includes(provider));
      scope({ agents: selected.length ? selected : null });
    }}><Select.Trigger aria-label="Agent types">{definition.scope.agents?.length ? `${definition.scope.agents.length} selected` : "All"}</Select.Trigger><Select.Content>{#each providers as provider (provider)}<Select.Item value={provider} label={agentInfo(provider).name} />{/each}</Select.Content></Select.Root></label>
    {#if definition.scope.agents?.length}<small>{definition.scope.agents.map(provider => agentInfo(provider).name).join(", ")}</small><button type="button" class="btn" onclick={() => scope({ agents: null })}>Use all agent types</button>{/if}
  </div>
  {#if topicLabels.size || definition.scope.topics?.length}
    <div class="filter">
      <label>Topics<Select.Root type="multiple" value={definition.scope.topics ?? []} onValueChange={(values) => scope({ topics: values.length ? values : null })}>
        <Select.Trigger aria-label="Topics">{definition.scope.topics?.length ? `${definition.scope.topics.length} selected` : "All"}</Select.Trigger>
        <Select.Content>{#each [...topicLabels] as [value, label] (value)}<Select.Item {value} {label} />{/each}</Select.Content>
      </Select.Root></label>
      {#if definition.scope.topics?.length}<small>{definition.scope.topics.map((id) => topicLabels.get(id) ?? "A topic no longer grouped").join(", ")}</small><button type="button" class="btn" onclick={() => scope({ topics: null })}>Use all topics</button>{/if}
    </div>
  {/if}
  {#if subjectLabels.size || definition.scope.subjects?.length}
    <div class="filter">
      <label>Subjects of choices<Select.Root type="multiple" value={definition.scope.subjects ?? []} onValueChange={(values) => scope({ subjects: values.length ? values : null })}>
        <Select.Trigger aria-label="Subjects of choices">{definition.scope.subjects?.length ? `${definition.scope.subjects.length} selected` : "All"}</Select.Trigger>
        <Select.Content>{#each [...subjectLabels] as [value, label] (value)}<Select.Item {value} {label} />{/each}</Select.Content>
      </Select.Root></label>
      {#if definition.scope.subjects?.length}<small>{definition.scope.subjects.map((id) => subjectLabels.get(id) ?? "A subject no longer merged").join(", ")}</small><button type="button" class="btn" onclick={() => scope({ subjects: null })}>Use all subjects</button>{/if}
    </div>
  {/if}
  <p>Filters combine: a chat must match every selected category{topicLabels.size || subjectLabels.size ? "; under topics or subjects, a chat with any of them" : ""}. Selecting an exporter limits the report to that custom agent.</p>
  <label class="choice"><Checkbox checked={definition.scope.exclude_subagents} onCheckedChange={(exclude_subagents) => scope({ exclude_subagents })} /><span>Exclude subagents</span></label>
</section>

<style>
  .scope, .dates { display: grid; gap: 12px; }
  .filter { display: grid; gap: 6px; min-width: 0; }
  .filter small { overflow-wrap: anywhere; }
  h2, p { margin: 0; }
  h2 { font-size: 15px; color: var(--text-strong); }
  label { display: grid; gap: 6px; font-size: 13px; }
  input { min-width: 0; width: 100%; padding: 8px; border: var(--border-outline); border-radius: var(--radius-4); background: var(--surface-well); color: var(--text-strong); }
  small, p { color: var(--text-muted); font-size: 12px; line-height: 1.5; }
  .choice { display: flex; align-items: center; gap: 8px; }
  .choice span { overflow-wrap: anywhere; min-width: 0; }
</style>
