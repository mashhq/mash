<script lang="ts">
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ArrowLeftIcon from "phosphor-svelte/lib/ArrowLeftIcon";
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { chartPoints, csv } from "../lib/insightChart";
import { chatHref } from "../lib/route.svelte";
import { scopeLabel, themePython } from "../lib/themeScope";
import type { ThemeMember, ThemeOptions, ThemeResult } from "../lib/themes";
import InsightChart from "./InsightChart.svelte";

let {
  result,
  scope,
  busy,
  onback,
  onrefresh,
  onchange,
  onsave,
  onanalyse,
}: {
  result: ThemeResult;
  scope: "local" | "shared";
  busy: boolean;
  onback: () => void;
  onrefresh: (options: ThemeOptions) => void;
  onchange: () => void;
  onsave: () => void;
  onanalyse: (members: readonly ThemeMember[], action: "topics" | "clusters") => void;
} = $props();
let view = $state("main");
let selected = $state<string | null>(null);
let details = $state(false);
let topicCount = $state(8);
let groupCount = $state(8);
let automatic = $state("auto");
let seen = $state("");
let host = $state<HTMLDivElement>();
const colors = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
  "var(--chart-7)",
  "var(--chart-8)",
];
$effect(() => {
  if (seen === result.run_id) return;
  seen = result.run_id;
  topicCount = result.provenance.request.topic_count;
  automatic = result.provenance.request.group_count === "auto" ? "auto" : "fixed";
  groupCount =
    typeof result.provenance.request.group_count === "number"
      ? result.provenance.request.group_count
      : 8;
  selected = null;
});
const chart = $derived(
  result.charts[view === "summary" ? "summary" : result.kind === "topics" ? "timeline" : "map"],
);
const points = $derived(
  chart?.visualization
    ? chartPoints(
        chart.columns.map((column) => column.name),
        chart.rows,
        {
          kind: chart.visualization.type,
          x: chart.visualization.x,
          y: chart.visualization.y,
          series: chart.visualization.color ?? "",
        },
      )
    : [],
);
const members = $derived(selected ? (result.memberships[selected] ?? []) : []);
const name = $derived(
  selected === "ungrouped"
    ? "Ungrouped"
    : (result.summaries.find((item) => item.id === selected)?.label ?? "Supporting chats"),
);
function evidence(row: number): void {
  if (!chart) return;
  const column = chart.columns.findIndex(
    (column) => column.name === (result.kind === "topics" ? "topic_id" : "cluster_id"),
  );
  const value = chart.rows[row]?.[column];
  selected = typeof value === "string" ? value : result.kind === "clusters" ? "ungrouped" : null;
}
function link(member: ThemeMember): string {
  const node =
    result.provenance.sources.find((source) => source.id === member.ref.source_id)?.node ?? "";
  return chatHref(member.ref.chat_id, node, member.first_message_id ?? "", scope === "shared");
}
function download(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
function exportChart(): void {
  const svg = host?.querySelector("svg");
  if (svg)
    download(
      new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" }),
      "mash-themes.svg",
    );
}
function exportTable(): void {
  if (chart)
    download(
      new Blob(
        [
          csv(
            chart.columns.map((column) => column.name),
            chart.rows,
          ),
        ],
        { type: "text/csv" },
      ),
      "mash-themes.csv",
    );
}
</script>

<section class="results">
  <div class="result-heading"><button class="btn sm" type="button" onclick={onback}><Icon icon={ArrowLeftIcon} size={16} />Themes</button><button class="btn" type="button" onclick={onsave}>Save view</button></div>
  <div><h2>{result.kind === "topics" ? "Your recurring themes" : `${result.unit === "turn" ? "Turns" : "Chats"} that belong together`}</h2><p>{result.coverage.analysed_units.toLocaleString()} {result.unit === "chat" ? "chats" : "turns"} · {result.text === "user" ? "Your messages" : "Full dialogue"}</p></div>
  <div class="scope"><span>{scopeLabel(result.provenance.request)}</span><div><button class="btn sm" type="button" onclick={onchange}>Change</button><button class="btn sm" type="button" onclick={() => details = true}>Details</button><button class="btn sm" type="button" disabled={busy} onclick={() => onrefresh(result.provenance.request)}><Icon icon={ArrowClockwiseIcon} size={14} />Refresh</button></div></div>
  {#if result.provenance.sources.some((source) => source.coverage !== "complete")}<p class="notice">These results cover the indexed history available on the selected machines.</p>{/if}
  {#if result.coverage.sampled}<p class="notice">Analysed a repeatable sample of {result.coverage.attempted_units.toLocaleString()} from {result.coverage.eligible_units.toLocaleString()} eligible {result.unit}s.</p>{/if}
  {#if result.coverage.empty_units || result.coverage.unusable_units}<p class="notice">{result.coverage.empty_units + result.coverage.unusable_units} {result.unit}s had too little usable text for this analysis.</p>{/if}
  {#each result.warnings as warning (warning)}<p class="notice">{warning}</p>{/each}
  <div class="plot">
    <div class="plot-heading"><ToggleGroup.Root type="single" value={view} onValueChange={(value) => { if (value) view = value; }} aria-label="Themes chart"><ToggleGroup.Item value="main">{result.kind === "topics" ? "Over time" : "Map"}</ToggleGroup.Item><ToggleGroup.Item value="summary">Summary</ToggleGroup.Item></ToggleGroup.Root><div><button class="btn sm" type="button" onclick={exportChart}>SVG</button><button class="btn sm" type="button" onclick={exportTable}>CSV</button></div></div>
    <div bind:this={host}>{#if chart}<InsightChart {points} spec={chart.vega_lite} kind={chart.visualization?.type ?? "bar"} title={chart.visualization?.title ?? "Themes"} onselect={evidence} height={340} />{/if}</div>
    {#if result.kind === "clusters" && view === "main"}<p class="caption">Each point is a {result.unit}. Distances in this two-dimensional view are approximate.</p>{/if}
    {#each chart?.warnings ?? [] as warning (warning)}<p class="caption">{warning}</p>{/each}
  </div>
  <div class="groups">{#each result.summaries as group, index (group.id)}<button class="group" type="button" onclick={() => selected = group.id}><i style:background={colors[index % colors.length]}></i><div><strong>{group.label}</strong><span>{result.kind === "topics" ? `${group.value.toFixed(1)} weighted ${result.unit}s` : `${group.value} ${result.unit}s`}</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/each}{#if result.ungrouped_count}<button class="group" type="button" onclick={() => selected = "ungrouped"}><i style:background={colors[result.summaries.length % colors.length]}></i><div><strong>Ungrouped</strong><span>{result.ungrouped_count} {result.unit}s with no close group</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/if}</div>
  {#if result.kind === "topics"}<p class="caption">A chat can contribute to several themes. Weighted counts show how its attention is shared.</p>{/if}
  <p class="caption">Updated {new Date(result.provenance.executed_at).toLocaleString()}</p>
</section>

<Dialog.Root open={selected !== null} onOpenChange={(open) => { if (!open) selected = null; }}><Dialog.Content class="w-[min(700px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}><div class="result-heading"><Dialog.Title>{name}</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close supporting chats"><Icon icon={XIcon} size={16} /></Dialog.Close></div><p>{members.length} supporting {result.unit}s</p><div class="evidence">{#each members as member (`${member.ref.source_id}:${member.ref.chat_id}:${member.ref.turn_id ?? ""}`)}<a href={link(member)}><span><strong>{member.title}</strong>{#if member.ref.turn_id}<small>Turn {member.ref.turn_id}</small>{/if}</span>{#if member.weight !== null}<span>{Math.round(member.weight * 100)}%</span>{/if}<Icon icon={ArrowSquareOutIcon} size={16} /></a>{/each}</div><div class="reanalyse"><button class="btn" type="button" disabled={!members.length} onclick={() => onanalyse(members, "topics")}>Find themes in these</button><button class="btn" type="button" disabled={!members.length} onclick={() => onanalyse(members, "clusters")}>Group these</button></div></Dialog.Content></Dialog.Root>

<Dialog.Root bind:open={details}><Dialog.Content class="w-[min(650px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}><div class="result-heading"><Dialog.Title>Analysis details</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close analysis details"><Icon icon={XIcon} size={16} /></Dialog.Close></div><p>{result.provenance.algorithm} · {result.provenance.device}</p><p>{result.provenance.embedding_model ?? "Themes are labelled from recurring words."}</p><div class="settings">{#if result.kind === "topics"}<label>Number of themes<input type="number" min="1" max="50" bind:value={topicCount} /></label>{:else}<label>Number of groups<Select.Root type="single" bind:value={automatic}><Select.Trigger aria-label="Number of groups">{automatic === "auto" ? "Discover automatically" : "Choose a number"}</Select.Trigger><Select.Content><Select.Item value="auto" label="Discover automatically" /><Select.Item value="fixed" label="Choose a number" /></Select.Content></Select.Root></label>{#if automatic === "fixed"}<label>Groups<input type="number" min="1" max="50" bind:value={groupCount} /></label>{/if}{/if}<button class="btn" type="button" disabled={busy} onclick={() => { details = false; onrefresh({ ...result.provenance.request, topic_count: topicCount, group_count: automatic === "auto" ? "auto" : groupCount }); }}>Run with these settings</button></div><h3>Coverage</h3><pre>{JSON.stringify(result.coverage, null, 2)}</pre><h3>Sources</h3>{#each result.provenance.sources as source (source.id)}<p>{source.node} · revision {source.revision} · {source.coverage}</p>{/each}<details><summary>Reproduce with Python</summary><pre>{themePython(result, scope === "shared")}</pre></details><details><summary>Provenance</summary><pre>{JSON.stringify(result.provenance, null, 2)}</pre></details></Dialog.Content></Dialog.Root>

<style>
  .results { display: grid; gap: 20px; min-width: 0; }
  .result-heading, .scope, .plot-heading, .reanalyse { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .scope { border: var(--border-outline); border-radius: var(--radius-7); padding: 12px; font-size: 13px; }
  .scope > div, .plot-heading > div { display: flex; gap: 6px; }
  h2 { font-size: 26px; letter-spacing: -0.035em; margin: 0; }
  p { color: var(--text-muted); line-height: 1.6; margin: 6px 0; font-size: 13px; }
  .plot { border: var(--border-outline); border-radius: var(--radius-9); padding: 18px; background: var(--surface-rail); min-width: 0; }
  .plot-heading { margin-bottom: 20px; }
  .groups { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: 10px; }
  .group { display: flex; gap: 12px; align-items: center; text-align: left; padding: 18px; border: var(--border-outline); border-radius: var(--radius-7); background: var(--surface-raised); color: var(--text-body); font: inherit; cursor: pointer; }
  .group:hover { background: var(--surface-hover); }
  .group div { flex: 1; display: grid; gap: 6px; }
  .group strong { font-size: 14px; }
  .group span { font-size: 12px; color: var(--text-muted); }
  i { width: 10px; height: 10px; border-radius: var(--radius-round); }
  .notice { padding: 10px 14px; background: var(--surface-muted); border-radius: var(--radius-5); }
  .caption { font-size: 12px; }
  .evidence { display: grid; max-height: 50vh; overflow: auto; margin: 16px 0; }
  .evidence a { display: flex; align-items: center; justify-content: space-between; gap: 10px; border-bottom: var(--border-divider); padding: 14px 0; text-decoration: none; color: var(--text-body); font-size: 13px; }
  .evidence a > span:first-child { flex: 1; display: grid; gap: 6px; }
  .evidence small { color: var(--text-muted); overflow-wrap: anywhere; }
  .settings { display: grid; gap: 14px; margin: 20px 0; }
  label { display: grid; gap: 6px; font-size: 13px; color: var(--text-muted); }
  input { padding: 10px; color: var(--text-body); background: var(--surface-field); border: var(--border-strong); border-radius: var(--radius-field); }
  pre { font: 11px/1.7 var(--type-mono); background: var(--surface-well); padding: 14px; border-radius: var(--radius-5); overflow: auto; }
  summary { cursor: pointer; margin: 14px 0; color: var(--text-muted); font-size: 13px; }
  @media (max-width: 600px) { .plot { padding: 10px; } .reanalyse button { width: 100%; } .scope > div { width: 100%; } }
</style>
