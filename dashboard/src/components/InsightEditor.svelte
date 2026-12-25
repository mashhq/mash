<script lang="ts">
import { createQuery } from "@tanstack/svelte-query";
import PlayIcon from "phosphor-svelte/lib/PlayIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import {
  activityQuery,
  type InsightFilters,
  type InsightGroup,
  type InsightMeasure,
} from "../lib/insightQueries";
import { type InsightQuery, insightSchemaOptions, parseParameters } from "../lib/insights";
import Code from "./Code.svelte";
import CodeField from "./CodeField.svelte";
import QueryError from "./QueryError.svelte";

let {
  filters,
  timeZone,
  running,
  initial,
  problem,
  onrun,
  oncancel,
}: {
  filters: InsightFilters;
  /** The home time zone the filters' days and the weeks are counted in. */
  timeZone: string;
  running: boolean;
  initial?: InsightQuery;
  /** Why the last query could not run, in the service's words about it. */
  problem?: string;
  onrun: (query: InsightQuery) => void;
  oncancel: () => void;
} = $props();
const schema = createQuery(() => insightSchemaOptions);
let mode = $state("visual");
let group = $state<InsightGroup>("week");
let measure = $state<InsightMeasure>("conversations");
let sql = $state("");
let parameters = $state("{}");
let failure = $state("");
let loaded = $state<InsightQuery | undefined>();
const generated = $derived(activityQuery(filters, timeZone, group, measure));
$effect(() => {
  if (initial && loaded !== initial) {
    loaded = initial;
    sql = initial.sql;
    parameters = JSON.stringify(initial.parameters, null, 2);
    mode = "sql";
  }
});
function changeMode(value: string): void {
  if (!value) return;
  if (value === "sql" && mode === "visual") {
    sql = generated.sql;
    parameters = JSON.stringify(generated.parameters, null, 2);
  }
  mode = value;
}
function run(): void {
  failure = "";
  try {
    onrun(
      mode === "visual" ? generated : { sql, parameters: parseParameters(JSON.parse(parameters)) },
    );
  } catch (error) {
    failure = error instanceof Error ? error.message : "Check your parameters.";
  }
}
</script>

<section class="editor">
  <div class="head">
    <ToggleGroup.Root type="single" value={mode} onValueChange={changeMode} aria-label="Query editor">
      <ToggleGroup.Item value="visual">Build a query</ToggleGroup.Item><ToggleGroup.Item value="sql">SQL</ToggleGroup.Item>
    </ToggleGroup.Root>
    <a href="#/settings?section=assistant">Ask Bondito about your history</a>
  </div>
  {#if mode === "visual"}
    <div class="builder">
      <label>Measure<Select.Root type="single" value={measure} onValueChange={(value) => { if (value === "conversations" || value === "messages") measure = value; }}><Select.Trigger aria-label="Measure">{measure}</Select.Trigger><Select.Content><Select.Item value="conversations" label="Conversations" /><Select.Item value="messages" label="Messages" /></Select.Content></Select.Root></label>
      <label>Group by<Select.Root type="single" value={group} onValueChange={(value) => { if (value === "week" || value === "agent" || value === "project" || value === "machine") group = value; }}><Select.Trigger aria-label="Group by">{group}</Select.Trigger><Select.Content>{#each ["week", "agent", "project", "machine"] as item (item)}<Select.Item value={item} label={item} />{/each}</Select.Content></Select.Root></label>
    </div>
    <p>The date range selects conversations by their start date. Message counts include messages in those conversations.</p>
    <details><summary>View generated SQL</summary><Code language="sql" text={generated.sql} class="insighteditor-code" /></details>
  {:else}
    <div class="sql-layout">
      <div class="fields">
        <label for="insight-sql">Read-only SQL</label>
        <CodeField id="insight-sql" language="sql" bind:value={sql} rows={12} placeholder="SELECT agent, count(*) FROM chats GROUP BY agent" onkeydown={(event) => { if ((event.metaKey || event.ctrlKey) && event.key === "Enter") { event.preventDefault(); if (!running) run(); } }} />
        <label for="insight-parameters">Bound parameters · JSON object</label>
        <CodeField id="insight-parameters" language="json" bind:value={parameters} rows={4} />
      </div>
      <aside aria-label="Analytical schema">
        <h3>Schema</h3>
        <QueryError title="Could not read the schema" query={schema} />
        {#if schema.isPending}<p>Loading schema…</p>{/if}
        {#each schema.data ?? [] as table (table.name)}<details><summary>{table.name}</summary><p>{table.description}</p><dl>{#each table.columns as column (column.name)}<dt>{column.name}<small>{column.type}</small></dt><dd>{column.description}</dd>{/each}</dl></details>{/each}
      </aside>
    </div>
  {/if}
  {#if failure}<p role="alert">{failure}</p>{/if}
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
  <div class="run"><button type="button" class="btn p" disabled={running} onclick={run}><Icon icon={PlayIcon} size={14} />{running ? "Running…" : "Run query"}</button>{#if running}<button class="btn" type="button" onclick={oncancel}>Cancel</button>{/if}</div>
</section>

<style>
  .editor { border: var(--border-outline); border-radius: var(--radius-box); padding: 20px; background: var(--surface-rail); }
  .head { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 12px; margin-bottom: 20px; }
  a, p, summary { font-size: 12px; color: var(--text-muted); }
  .builder { display: flex; gap: 16px; }
  .builder label { min-width: 180px; }
  label { display: flex; flex-direction: column; gap: 6px; font-size: 12px; color: var(--text-muted); }
  .sql-layout { display: grid; grid-template-columns: minmax(0, 1fr) 240px; gap: 20px; }
  .fields { display: grid; gap: 8px; min-width: 0; }
  aside { min-width: 0; max-height: 430px; overflow: auto; }
  h3 { margin: 0 0 12px; font-size: 13px; }
  aside details { padding: 9px 0; border-top: var(--border-divider); }
  summary { cursor: pointer; }
  dl { margin-bottom: 0; } dt { font: 11px var(--type-mono); color: var(--text-body); } small { display: block; color: var(--text-faint); font-size: 10px; }
  dd { margin: 4px 0 12px; font-size: 11px; color: var(--text-muted); }
  :global(.insighteditor-code) { font: 11px/1.6 var(--type-mono); overflow: auto; }
  .problem { margin: 12px 0 0; padding-left: 10px; border-left: 2px solid var(--status-needs-you); color: var(--text-body); line-height: 1.6; overflow-wrap: anywhere; }
  .run { display: flex; gap: 8px; margin-top: 20px; }
  @media (max-width: 700px) { .sql-layout { grid-template-columns: minmax(0, 1fr); } .builder { flex-wrap: wrap; } aside { max-height: 240px; } }
</style>
