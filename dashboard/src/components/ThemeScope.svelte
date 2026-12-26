<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import { Checkbox } from "$lib/components/ui/checkbox";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { agentInfo, agents, isAgent } from "../lib/agents";
import { stableRead } from "../lib/queries";
import { filterSelection } from "../lib/themeScope";
import { type ThemeOptions, type ThemeSource, themeCatalog, type UnitRef } from "../lib/themes";
import { dayOf, zoneName } from "../lib/zoneDays";
import QueryError from "./QueryError.svelte";

let {
  options,
  timeZone,
  sources,
  oneChat = false,
  onchange,
  onclose,
}: {
  options: ThemeOptions;
  /** The home time zone From and Through are days in. */
  timeZone: string;
  sources: readonly ThemeSource[];
  oneChat?: boolean;
  onchange: (options: ThemeOptions) => void;
  onclose: () => void;
} = $props();
let mode = $state("all");
let unit = $state<"chat" | "turn">("chat");
let text = $state<"user" | "dialogue">("user");
let inputs = $state<"chats" | "memories" | "both">("chats");
let selected = $state<readonly UnitRef[]>([]);
let filters = $state({ since: "", until: "", project: "", agent: "", machine: "" });
let source = $state("");
let search = $state("");
let initialized = false;
$effect(() => {
  if (initialized) return;
  initialized = true;
  const selection = options.selection;
  mode = oneChat ? "one" : selection.chats ? "selected" : "all";
  selected = oneChat && selection.chats?.length !== 1 ? [] : (selection.chats ?? []);
  unit = options.unit;
  text = options.text;
  inputs = options.inputs ?? "chats";
  filters = {
    since: selection.start ? dayOf(Date.parse(selection.start), timeZone) : "",
    until: selection.end ? dayOf(Date.parse(selection.end) - 1, timeZone) : "",
    project: selection.projects?.[0] ?? "",
    agent: selection.exporters?.[0]
      ? `custom:${selection.exporters[0]}`
      : (selection.agents?.[0] ?? ""),
    machine: "",
  };
  source = selection.sources?.[0] ?? "";
});
const choices = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "theme-chats"],
  queryFn: ({ signal }: { signal: AbortSignal }) => themeCatalog(signal),
}));
const chats = $derived(
  (choices.data?.chats ?? [])
    .filter(
      (chat) =>
        (!filters.project || chat.project === filters.project) &&
        (!filters.agent || chat.agent === filters.agent) &&
        (!source || chat.source_id === source) &&
        (!filters.since || (!!chat.updated_at && chat.updated_at >= filters.since)) &&
        (!filters.until || (!!chat.started_at && chat.started_at.slice(0, 10) <= filters.until)) &&
        chat.title.toLocaleLowerCase().includes(search.toLocaleLowerCase()),
    )
    .map((chat) => ({ ...chat, chat_id: chat.id })),
);
const machines = $derived(choices.data?.sources ?? sources);
const agentChoices = $derived(
  [...new Set([...Object.keys(agents), ...(choices.data?.chats ?? []).map((chat) => chat.agent)])]
    .filter(isAgent)
    .sort(),
);
function includes(ref: UnitRef): boolean {
  return selected.some((item) => item.source_id === ref.source_id && item.chat_id === ref.chat_id);
}
function toggle(ref: UnitRef, checked: boolean): void {
  if (mode === "one") {
    selected = checked ? [ref] : [];
    return;
  }
  selected = checked
    ? [...selected, ref]
    : selected.filter((item) => item.source_id !== ref.source_id || item.chat_id !== ref.chat_id);
}
function apply(): void {
  onchange({
    ...options,
    unit: mode === "one" ? "turn" : unit,
    text,
    inputs,
    selection:
      mode === "all"
        ? filterSelection(filters, source, timeZone)
        : { chats: selected.map(({ source_id, chat_id }) => ({ source_id, chat_id })) },
  });
  onclose();
}
</script>

<Dialog.Root open onOpenChange={(open) => { if (!open) onclose(); }}>
  <Dialog.Content class="w-[min(650px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}>
    <header><Dialog.Title>Choose what to explore</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close scope"><Icon icon={XIcon} size={16} /></Dialog.Close></header>
    <ToggleGroup.Root type="single" value={mode} onValueChange={(value) => { if (value) { mode = value; selected = []; } }} aria-label="Chats to analyse"><ToggleGroup.Item value="all">All chats</ToggleGroup.Item><ToggleGroup.Item value="selected">Choose chats</ToggleGroup.Item><ToggleGroup.Item value="one">One chat</ToggleGroup.Item></ToggleGroup.Root>
    <div class="filters">
      <label>From<input type="date" bind:value={filters.since} /></label><label>Through<input type="date" bind:value={filters.until} /></label>
      <label>Project<input placeholder="All projects" bind:value={filters.project} /></label>
      <label>Agent<Select.Root type="single" bind:value={filters.agent}><Select.Trigger aria-label="Agent">{isAgent(filters.agent) ? agentInfo(filters.agent).name : "All agents"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="" label="All agents" />{#each agentChoices as agent (agent)}<Select.Item value={agent} label={agentInfo(agent).name} />{/each}</Select.Content></Select.Root></label>
      <label>Machine<Select.Root type="single" bind:value={source}><Select.Trigger aria-label="Machine">{machines.find((item) => item.id === source)?.node ?? "All machines"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="" label="All machines" />{#each machines as item (item.id)}<Select.Item value={item.id} label={item.node} />{/each}</Select.Content></Select.Root></label>
    </div>
    {#if mode === "all"}<p>Dates are in {zoneName(timeZone)}.</p>{/if}
    {#if mode !== "all"}
      <p>These filters help find chats. The analysis will use the complete chats you select.</p>
      <label>Find a chat<input placeholder="Search chat titles" bind:value={search} /></label>
      <QueryError title="Could not find chats" query={choices} />
      {#if choices.isFetching}<p role="status">Finding chats…</p>{/if}
      <div class="choices">{#each chats as chat (`${chat.source_id}:${chat.chat_id}`)}<label class="choice"><Checkbox checked={includes(chat)} onCheckedChange={(checked) => toggle({ source_id: chat.source_id, chat_id: chat.chat_id }, checked)} /><span><strong>{chat.title}</strong><small>{chat.agent}</small></span></label>{/each}</div>
      <p>{selected.length} selected{choices.data?.truncated ? " · The catalog contains the first 10,000 indexed chats." : ""}</p>
    {/if}
    <div class="filters">
      {#if mode !== "one"}<label>Compare<Select.Root type="single" value={unit} onValueChange={(value) => { if (value === "chat" || value === "turn") unit = value; }}><Select.Trigger aria-label="Analysis unit">{unit === "chat" ? "Whole chats" : "Individual turns"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="chat" label="Whole chats" /><Select.Item value="turn" label="Individual turns" /></Select.Content></Select.Root></label>{/if}
      <label>Read<Select.Root type="single" value={inputs} onValueChange={(value) => { if (value === "chats" || value === "memories" || value === "both") inputs = value; }}><Select.Trigger aria-label="Inputs to analyse">{inputs === "chats" ? "Chats" : inputs === "memories" ? "Saved memories" : "Chats and memories"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="chats" label="Chats" /><Select.Item value="memories" label="Saved memories" /><Select.Item value="both" label="Chats and memories" /></Select.Content></Select.Root></label>
      <label>Include<Select.Root type="single" value={text} onValueChange={(value) => { if (value === "user" || value === "dialogue") text = value; }}><Select.Trigger aria-label="Text to analyse">{text === "user" ? "Your messages" : "Full dialogue"}</Select.Trigger><Select.Content class="z-80"><Select.Item value="user" label="Your messages" /><Select.Item value="dialogue" label="Full dialogue" /></Select.Content></Select.Root></label>
    </div>
    <button class="btn p apply" type="button" disabled={mode !== "all" && selected.length === 0} onclick={apply}>Use this selection</button>
  </Dialog.Content>
</Dialog.Root>

<style>
  header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 20px; }
  .filters { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px; margin: 20px 0; }
  label { display: flex; flex-direction: column; gap: 7px; color: var(--text-muted); font-size: 12px; min-width: 0; }
  input { width: 100%; min-width: 0; padding: 10px 12px; border: var(--border-strong); border-radius: var(--radius-field); background: var(--surface-field); color: var(--text-body); font: inherit; color-scheme: dark; }
  .choices { max-height: 240px; overflow: auto; margin: 12px 0; border: var(--border-outline); border-radius: var(--radius-5); }
  .choice { display: flex; flex-direction: row; align-items: center; gap: 12px; padding: 12px; border-bottom: var(--border-divider); cursor: pointer; }
  .choice span { display: grid; gap: 4px; }
  strong { font-weight: var(--weight-strong); color: var(--text-body); }
  p, small { color: var(--text-muted); font-size: 12px; line-height: 1.6; }
  .apply { width: 100%; margin-top: 8px; }
</style>
