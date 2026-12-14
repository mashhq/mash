<script lang="ts">
import { createQuery, useQueryClient } from "@tanstack/svelte-query";
import * as Select from "$lib/components/ui/select";
import { assistantOptions } from "../lib/assistant";
import { onChange } from "../lib/live";
import { stableRead } from "../lib/queries";
import { documents, readDocument, type SavedDocument } from "../lib/reportDocuments";
import QueryError from "./QueryError.svelte";
import ReportEditor from "./ReportEditor.svelte";
import ReportReader from "./ReportReader.svelte";
import Skeleton from "./Skeleton.svelte";

let { params, timeZone }: { params: string; timeZone: string } = $props();
const client = useQueryClient();
const listKey = ["insights", "report-documents"];
const list = createQuery(() => ({
  ...stableRead,
  queryKey: listKey,
  queryFn: ({ signal }: { signal: AbortSignal }) => documents({ action: "list" }, signal),
}));
const assistant = createQuery(() => assistantOptions);
const requested = $derived(new URLSearchParams(params).get("document"));
const selected = $derived(
  requested ? list.data?.reports.find((report) => report.id === requested) : list.data?.reports[0],
);
const report = createQuery(() => ({
  ...stableRead,
  queryKey: ["insights", "report-document", selected?.id, selected?.revision],
  enabled: selected !== undefined,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    selected ? readDocument(selected, signal) : Promise.reject(new Error("Choose a report.")),
}));
let editing = $state(false);
let creating = $state(false);
$effect(() =>
  onChange(() => {
    void client.invalidateQueries({ queryKey: ["insights", "report-document"] });
    void client.invalidateQueries({ queryKey: ["insights", "report-chart"] });
  }),
);
function choose(id: string) {
  if (!id) return;
  editing = false;
  creating = false;
  location.hash = `#/insights?tab=reports&document=${encodeURIComponent(id)}`;
}
function saved(report: SavedDocument) {
  client.setQueryData(listKey, {
    reports: [report, ...(list.data?.reports ?? []).filter((item) => item.id !== report.id)],
  });
  choose(report.id);
}
</script>

<div class="documents">
  <header class="toolbar">
    <Select.Root type="single" value={selected?.id ?? ""} onValueChange={choose}>
      <Select.Trigger aria-label="Saved report">{selected?.definition.name ?? "Choose a report"}</Select.Trigger>
      <Select.Content>{#each list.data?.reports ?? [] as item (item.id)}<Select.Item value={item.id} label={item.definition.name} />{/each}</Select.Content>
    </Select.Root>
    <button class="btn" type="button" onclick={() => { creating = true; editing = true; }}>New report</button>
    {#if selected}<button class="btn" type="button" onclick={() => { creating = false; editing = !editing; }}>{editing && !creating ? "Close setup" : "Edit report"}</button><button class="btn" type="button" disabled={report.isFetching} onclick={() => void report.refetch()}>Refresh evidence</button>{/if}
  </header>
  <QueryError title="Could not list your reports" query={list} />
  {#if list.isPending}<Skeleton rows={3} />{/if}
  <div class="workspace" class:editing>
    {#if editing}
      <aside aria-label="Report setup">{#key creating ? "new" : `${selected?.id}:${selected?.revision}`}<ReportEditor saved={creating ? null : selected ?? null} {timeZone} onsave={saved} oncancel={() => editing = false} />{/key}</aside>
    {/if}
    <div class="reading">
      {#if selected}
        <QueryError title="Could not read this report" query={report} />
        {#if report.data}<ReportReader page={report.data} mashy={assistant.data?.enabled === true} oncomplete={() => void report.refetch()} />
        {:else if report.isPending}<Skeleton rows={5} />{/if}
      {:else if !list.isPending && !list.error}
        <div class="empty"><h1>{requested ? "Report not found" : "Your reports"}</h1><p>{requested ? "This saved report may have been deleted. Choose another report or create one." : "Build a report with measured facts, charts, and cited reflections on how you work with your agents."}</p><p>Start from Your month’s sections, choose the scope, then generate the sections you want.</p></div>
      {/if}
    </div>
  </div>
</div>

<style>
  .documents, .workspace, .reading { display: grid; gap: 24px; min-width: 0; }
  .toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  aside { min-width: 0; padding: 20px; background: var(--surface-well); border: var(--border-outline); border-radius: var(--radius-4); }
  .empty { display: grid; gap: 12px; padding-block: 24px; }
  h1, p { margin: 0; }
  h1 { color: var(--text-strong); font-size: 24px; }
  p { color: var(--text-muted); line-height: 1.6; }
  @media (min-width: 1100px) { .workspace.editing { grid-template-columns: minmax(280px, 340px) minmax(0, 1fr); align-items: start; } }
  @media (max-width: 1099px) { .workspace.editing .reading { display: none; } }
</style>
