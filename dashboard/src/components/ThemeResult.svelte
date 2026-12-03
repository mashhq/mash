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
import type { VegaChartSpec } from "../lib/vegaChart";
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
let activeTopic = $state("");
let activeTerm = $state<number | null>(null);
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
  activeTopic = [...result.summaries].sort((a, b) => b.value - a.value)[0]?.id ?? "";
  activeTerm = null;
  view = "main";
});
const topics = $derived([...result.summaries].sort((a, b) => b.value - a.value));
const topic = $derived(result.summaries.find((item) => item.id === activeTopic));
const topicIndex = $derived(result.summaries.findIndex((item) => item.id === activeTopic));
const cloud = $derived(result.kind === "topics" && view === "main");
const chart = $derived(
  result.charts[
    view === "summary"
      ? "summary"
      : result.kind === "clusters"
        ? "map"
        : view === "timeline"
          ? "timeline"
          : `wordcloud:${activeTopic}`
  ],
);
const totalWeight = $derived(result.summaries.reduce((sum, item) => sum + item.value, 0));
const supporting = $derived(result.memberships[activeTopic] ?? []);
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
const term = $derived(points.find((point) => point.row === activeTerm));
const members = $derived(selected ? (result.memberships[selected] ?? []) : []);
const name = $derived(
  selected === "ungrouped"
    ? "Ungrouped"
    : (result.summaries.find((item) => item.id === selected)?.label ?? "Supporting chats"),
);
function evidence(row: number): void {
  if (!chart) return;
  if (cloud) {
    activeTerm = row;
    return;
  }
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
function thumbnailSpec(spec: VegaChartSpec | null | undefined): VegaChartSpec | null {
  if (!spec || !Array.isArray(spec.data)) return spec ?? null;
  return {
    ...spec,
    data: spec.data.map((data: unknown) => {
      if (!data || typeof data !== "object" || !("values" in data) || !Array.isArray(data.values))
        return data;
      return { ...data, values: data.values.slice(0, 6) };
    }),
  };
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
    <div class="plot-heading"><ToggleGroup.Root type="single" value={view} onValueChange={(value) => { if (value) view = value; }} aria-label="Themes chart"><ToggleGroup.Item value="main">{result.kind === "topics" ? "Word clouds" : "Map"}</ToggleGroup.Item>{#if result.kind === "topics"}<ToggleGroup.Item value="timeline">Over time</ToggleGroup.Item>{/if}<ToggleGroup.Item value="summary">Summary</ToggleGroup.Item></ToggleGroup.Root><div><button class="btn sm" type="button" disabled={!chart} onclick={exportChart}>SVG</button><button class="btn sm" type="button" disabled={!chart} onclick={exportTable}>CSV</button></div></div>
    <div class:theme-layout={cloud}>
      <div class="stage">
        {#if cloud && topic}<div class="stage-heading"><h3><i style:background={colors[topicIndex % colors.length]}></i>{topic.label}</h3><p>{totalWeight > 0 ? `${(topic.value / totalWeight * 100).toFixed(1)}% of ${result.unit} weight` : `${topic.value.toFixed(1)} weighted ${result.unit}s`}</p></div>{/if}
        <div class:cloud-plot={cloud} bind:this={host}>
          {#if chart}<InsightChart {points} spec={chart.vega ?? chart.vega_lite} kind={chart.visualization?.type ?? "bar"} title={chart.visualization?.title ?? "Themes"} onselect={evidence} height={cloud ? 330 : 380} accentIndex={topicIndex} />
          {:else if cloud}<div class="missing-cloud"><p>This saved result has no term weights for a word cloud.</p><button class="btn" type="button" disabled={busy} onclick={() => onrefresh(result.provenance.request)}>Refresh themes</button></div>{/if}
        </div>
        {#if cloud && topic}
          {#if chart}<p class="caption">Word size shows the strength of association within this theme. Open Inspect chart values for all terms and weights.</p>{/if}
          {#if term}<p class="term-detail"><strong>{term.label}</strong><span>Term weight {term.value.toPrecision(3)}</span><button class="btn sm" type="button" onclick={() => activeTerm = null}>Clear</button></p>{/if}
          <div class="supporting"><div class="result-heading"><h4>Supporting {result.unit}s</h4><button class="btn sm" type="button" onclick={() => selected = activeTopic}>View all {supporting.length}<Icon icon={ArrowSquareOutIcon} size={14} /></button></div>
            {#each supporting.slice(0, 3) as member (`${member.ref.source_id}:${member.ref.chat_id}:${member.ref.turn_id ?? ""}`)}<a href={link(member)}><span>{member.title}</span><Icon icon={ArrowSquareOutIcon} size={14} /></a>{/each}
          </div>
        {/if}
      </div>
      {#if cloud}<div class="cloud-selector"><ToggleGroup.Root type="single" value={activeTopic} onValueChange={(value) => { if (value) { activeTopic = value; activeTerm = null; } }} aria-label="Select a theme" class="theme-cards">
        {#each topics as item (item.id)}
          {@const index = result.summaries.findIndex((summary) => summary.id === item.id)}
          {@const thumbnail = result.charts[`wordcloud:${item.id}`]}
          <ToggleGroup.Item value={item.id} class="theme-card" aria-label={`${item.label}, ${totalWeight > 0 ? (item.value / totalWeight * 100).toFixed(1) : 0}% of ${result.unit} weight${thumbnail ? ", top six terms" : ""}`} style={`--theme-color: ${colors[index % colors.length]}`}>
            <div class="cloud-thumbnail" aria-hidden="true">{#if thumbnail}<InsightChart spec={thumbnailSpec(thumbnail.vega ?? thumbnail.vega_lite)} kind="wordcloud" title={`Top six terms for ${item.label}`} height={108} showLegend={false} accentIndex={index} />{:else}<span>{item.keywords.join(" · ") || item.label}</span>{/if}</div>
            <div class="card-label"><strong><i style:background={colors[index % colors.length]}></i>{item.label}</strong><span>{totalWeight > 0 ? (item.value / totalWeight * 100).toFixed(1) : 0}% of {result.unit} weight</span></div>
          </ToggleGroup.Item>
        {/each}
      </ToggleGroup.Root></div>{/if}
    </div>
    {#if result.kind === "clusters" && view === "main"}<p class="caption">Each point is a {result.unit}. Distances in this two-dimensional view are approximate.</p>{/if}
    {#each chart?.warnings ?? [] as warning (warning)}<p class="caption">{warning}</p>{/each}
  </div>
  {#if !cloud}<div class="groups">{#each result.summaries as group, index (group.id)}<button class="group" type="button" onclick={() => selected = group.id}><i style:background={colors[index % colors.length]}></i><div><strong>{group.label}</strong><span>{result.kind === "topics" ? `${group.value.toFixed(1)} weighted ${result.unit}s` : `${group.value} ${result.unit}s`}</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/each}{#if result.ungrouped_count}<button class="group" type="button" onclick={() => selected = "ungrouped"}><i style:background={colors[result.summaries.length % colors.length]}></i><div><strong>Ungrouped</strong><span>{result.ungrouped_count} {result.unit}s with no close group</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/if}</div>{/if}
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
  .theme-layout { display: grid; grid-template-columns: minmax(0, 1.65fr) minmax(260px, 1fr); gap: 24px; align-items: start; }
  .stage { min-width: 0; }
  .stage-heading { margin: 0 0 16px; }
  .stage-heading h3 { display: flex; align-items: center; gap: 10px; font-size: 23px; letter-spacing: -0.035em; color: var(--text-strong); margin: 0; overflow-wrap: anywhere; }
  .stage-heading p { margin-left: 20px; }
  .cloud-plot { border-radius: var(--radius-7); background: var(--surface-well); overflow: hidden; }
  .cloud-plot :global(details) { padding: 0 12px 12px; }
  .cloud-selector { min-width: 0; }
  .cloud-selector :global(.theme-cards) { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; padding: 0; background: none; }
  .cloud-selector :global([data-slot="toggle-group-indicator"]) { display: none; }
  .cloud-selector :global(.theme-card) { --theme-color: var(--chart-1); display: block; min-width: 0; overflow: hidden; padding: 0; border: var(--border-strong); border-radius: var(--radius-7); background: var(--surface-raised); text-align: left; box-shadow: none; }
  .cloud-selector :global(.theme-card[data-state="on"]) { border-color: var(--theme-color); background: var(--surface-raised); }
  .cloud-thumbnail { pointer-events: none; background: var(--surface-well); min-height: 108px; }
  .cloud-thumbnail > span { display: block; padding: 22px 14px; color: var(--text-muted); }
  .card-label { padding: 12px; }
  .card-label strong { display: flex; align-items: center; gap: 7px; color: var(--text-strong); font-size: 12px; overflow-wrap: anywhere; }
  .card-label span { display: block; margin-top: 5px; font-size: 11px; color: var(--text-muted); }
  .supporting { margin-top: 22px; border-top: var(--border-divider); padding-top: 14px; }
  h4 { margin: 0; font-size: 13px; color: var(--text-muted); font-weight: var(--weight-label); }
  .supporting a { display: flex; gap: 12px; align-items: center; justify-content: space-between; padding: 13px 0; border-bottom: var(--border-divider); text-decoration: none; color: var(--text-body); font-size: 13px; }
  .supporting a span { overflow-wrap: anywhere; }
  .supporting a:hover { color: var(--text-strong); }
  .term-detail { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .term-detail strong { color: var(--text-strong); }
  .missing-cloud { min-height: 260px; display: grid; place-content: center; gap: 12px; padding: 20px; text-align: center; }
  .groups { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: 10px; }
  .group { display: flex; gap: 12px; align-items: center; text-align: left; padding: 18px; border: var(--border-outline); border-radius: var(--radius-7); background: var(--surface-raised); color: var(--text-body); font: inherit; cursor: pointer; }
  .group:hover { background: var(--surface-hover); }
  .group div { flex: 1; display: grid; gap: 6px; }
  .group strong { font-size: 14px; }
  .group span { font-size: 12px; color: var(--text-muted); }
  i { display: inline-block; flex-shrink: 0; width: 8px; height: 8px; border-radius: var(--radius-round); }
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
  @media (max-width: 900px) { .theme-layout { grid-template-columns: minmax(0, 1fr); } .cloud-selector { grid-row: 1; } .cloud-selector :global(.theme-cards) { display: flex; flex-wrap: nowrap; overflow-x: auto; padding: 3px; } .cloud-selector :global(.theme-card) { flex: 0 0 165px; } }
  @media (max-width: 600px) { .plot { padding: 10px; } .plot-heading { gap: 14px; } .reanalyse button { width: 100%; } .scope > div { width: 100%; } .stage-heading h3 { font-size: 21px; } }
</style>
