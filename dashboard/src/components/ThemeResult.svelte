<script lang="ts">
import ArrowClockwiseIcon from "phosphor-svelte/lib/ArrowClockwiseIcon";
import ArrowLeftIcon from "phosphor-svelte/lib/ArrowLeftIcon";
import ArrowSquareOutIcon from "phosphor-svelte/lib/ArrowSquareOutIcon";
import XIcon from "phosphor-svelte/lib/XIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Dialog from "$lib/components/ui/dialog";
import { Switch } from "$lib/components/ui/switch";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { inlinedSvg } from "../lib/chartSvg";
import { nativeKind } from "../lib/chartView";
import { clusterMapSample, completeClusterCharts, mapChats } from "../lib/clusterMap";
import { chartPoints, csv } from "../lib/insightChart";
import { chartLayout, mapSvg } from "../lib/mapSvg";
import { chatHref } from "../lib/route.svelte";
import { defaultThemePresentation, type ThemePresentation } from "../lib/themeControls";
import { chartRows } from "../lib/themeGroups";
import { presentThemes } from "../lib/themePresentation";
import { scopeLabel, supportDays } from "../lib/themeScope";
import {
  supportingExamples,
  type ThemeMember,
  type ThemeOptions,
  type ThemeResult,
} from "../lib/themes";
import type { ThemeChart } from "../lib/themeTypes";
import { cloudWords } from "../lib/wordcloud";
import ChartView from "./ChartView.svelte";
import ClusterMap from "./ClusterMap.svelte";
import ThemeDetails from "./ThemeDetails.svelte";
import WordCloud from "./WordCloud.svelte";

let {
  result: original,
  timeZone,
  presentation = defaultThemePresentation(),
  previous = null,
  onpresentation = () => {},
  onsettings = () => {},
  busy,
  onback,
  onrefresh,
  onchange,
  onsave,
  onanalyse,
}: {
  result: ThemeResult;
  /** The home time zone the selection's days are shown in. */
  timeZone: string;
  presentation?: ThemePresentation;
  previous?: ThemeResult | null;
  onpresentation?: (presentation: ThemePresentation) => void;
  onsettings?: () => void;
  busy: boolean;
  onback: () => void;
  onrefresh: (options: ThemeOptions) => void;
  onchange: () => void;
  onsave: () => void;
  onanalyse: (members: readonly ThemeMember[], action: "topics" | "clusters") => void;
} = $props();
const result = $derived(presentThemes(completeClusterCharts(original), presentation));
let view = $state("main");
let activeTopic = $state("");
let activeTerm = $state<number | null>(null);
let selected = $state<string | null>(null);
let details = $state(false);
let weak = $state(false);
let rename = $state("");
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
  selected = null;
  activeTopic = [...result.summaries].sort((a, b) => b.value - a.value)[0]?.id ?? "";
  activeTerm = null;
  view = "main";
});
$effect(() => {
  if (!result.summaries.some((summary) => summary.id === activeTopic))
    activeTopic = result.summaries[0]?.id ?? "";
});
$effect(() => {
  rename = result.summaries.find((summary) => summary.id === selected)?.label ?? "";
  weak = false;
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
        ? view === "main" && result.charts.groups
          ? "groups"
          : "map"
        : view === "timeline"
          ? "timeline"
          : `wordcloud:${activeTopic}`
  ],
);
const totalWeight = $derived(original.summaries.reduce((sum, item) => sum + item.value, 0));
const supporting = $derived(result.memberships[activeTopic] ?? []);
const examples = $derived(supportingExamples(result, activeTopic));
const plottedRows = $derived(chartRows(chart));
const mapped = $derived(result.kind === "clusters" && view !== "summary");
const mapChatsByRow = $derived(mapChats(original, plottedRows));
const sample = $derived(chart && mapped ? clusterMapSample(result, chart) : null);
const points = $derived(
  chart?.visualization
    ? chartPoints(
        chart.columns.map((column) => column.name),
        chart.rows,
        {
          kind: chart.visualization.type,
          x: chart.visualization.x,
          y: chart.visualization.y ?? "",
          series: chart.visualization.color ?? "",
        },
      ).map((point) => ({
        ...point,
        row:
          typeof plottedRows[point.row]?.__mash_row === "number"
            ? Number(plottedRows[point.row]?.__mash_row)
            : point.row,
      }))
    : [],
);
const term = $derived(points.find((point) => point.row === activeTerm));
const members = $derived(
  selected === "focus-excluded"
    ? original.focus_excluded.map((entry) => ({ ...entry.member, weight: entry.similarity }))
    : selected
      ? ((weak && result.score_kind !== "assignment" ? result.all_memberships : result.memberships)[
          selected
        ] ?? [])
      : [],
);
const selectedSummary = $derived(original.summaries.find((summary) => summary.id === selected));
const name = $derived(
  selected === "focus-excluded"
    ? "Outside the focus"
    : selected === "unclassified"
      ? result.score_kind === "assignment"
        ? "Unassigned"
        : "Unclassified"
      : selected === "ungrouped"
        ? "Ungrouped"
        : (result.summaries.find((item) => item.id === selected)?.label ?? "Supporting chats"),
);
function amount(value: number): string {
  if (result.score_kind === "cosine_similarity") return `${value} matching ${result.unit}s`;
  if (result.score_kind === "assignment") return `${value} assigned ${result.unit}s`;
  return totalWeight > 0
    ? `${((value / totalWeight) * 100).toFixed(1)}% of ${result.unit} weight`
    : `${value.toFixed(1)} weighted ${result.unit}s`;
}
function renameSelected(): void {
  if (!selectedSummary?.signature || !rename.trim()) return;
  onpresentation({
    ...presentation,
    labels: [
      ...presentation.labels.filter((entry) => entry.signature !== selectedSummary.signature),
      { signature: selectedSummary.signature, label: rename.trim() },
    ],
  });
}
function evidence(row: number): void {
  if (!chart) return;
  if (cloud) {
    activeTerm = row;
    return;
  }
  const column = chart.columns.findIndex(
    (column) => column.name === (result.kind === "topics" ? "topic_id" : "cluster_id"),
  );
  const plotted = plottedRows.find((value) => value.__mash_row === row);
  const value =
    plotted?.[result.kind === "topics" ? "topic_id" : "cluster_id"] ?? chart.rows[row]?.[column];
  selected = typeof value === "string" ? value : result.kind === "clusters" ? "ungrouped" : null;
}
function link(member: ThemeMember): string {
  const node =
    result.provenance.sources.find((source) => source.id === member.ref.source_id)?.node ?? "";
  return chatHref(member.ref.chat_id, node, member.first_message_id ?? "");
}
function words(shown: ThemeChart | undefined, limit?: number) {
  if (!shown?.visualization) return [];
  return cloudWords(
    shown.columns,
    shown.rows.slice(0, limit),
    shown.visualization,
    presentation,
    shown.row_ids,
  );
}
function download(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
async function exportChart(): Promise<void> {
  const drawn = host?.querySelector<SVGSVGElement>("figure > svg, .chart-view .plot svg");
  const area = { width: host?.clientWidth ?? 0, height: 520 };
  // The map is drawn with WebGL: its export is the whole map drawn as SVG.
  const layout = chart && mapped && !drawn ? chartLayout(chart, mapChatsByRow, area) : null;
  const svg = drawn
    ? inlinedSvg(drawn)
    : host && layout
      ? mapSvg(layout, area, host, mapChatsByRow, chart?.visualization?.title ?? "Related chats")
      : null;
  if (svg) {
    const exported = svg;
    const metadata = document.createElementNS("http://www.w3.org/2000/svg", "metadata");
    metadata.id = "mash-provenance";
    metadata.textContent = JSON.stringify(
      chart?.provenance ?? { ...original.provenance, presentation },
    );
    exported.appendChild(metadata);
    download(
      new Blob([new XMLSerializer().serializeToString(exported)], { type: "image/svg+xml" }),
      "mash-themes.svg",
    );
  }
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
  <div class="result-heading"><button class="btn sm" type="button" onclick={onback}><Icon icon={ArrowLeftIcon} size={16} />Themes</button><button class="btn" type="button" onclick={onsave}>Save chart</button></div>
  <div><h2>{result.kind === "topics" ? result.score_kind === "cosine_similarity" ? "Your categories" : "Your recurring themes" : `${result.unit === "turn" ? "Turns" : "Chats"} that belong together`}</h2><p>{result.coverage.analysed_units.toLocaleString()} {result.unit === "chat" ? "chats" : "turns"} · {result.text === "user" ? "Your messages" : "Full dialogue"}</p></div>
  <div class="scope"><span>{scopeLabel(result.provenance.request, timeZone)}</span><div><button class="btn sm" type="button" onclick={onchange}>Change</button><button class="btn sm" type="button" onclick={onsettings}>Refine</button><button class="btn sm" type="button" onclick={() => details = true}>Details{previous ? " and comparison" : ""}</button><button class="btn sm" type="button" disabled={busy} onclick={() => onrefresh(result.provenance.request)}><Icon icon={ArrowClockwiseIcon} size={14} />Refresh</button></div></div>
  <div class="display-settings">{#if original.summaries.some((summary) => summary.qualification?.status === "excluded")}<label><Switch checked={presentation.show_excluded} onCheckedChange={(checked) => onpresentation({ ...presentation, show_excluded: checked })} />Show excluded themes</label>{/if}{#if original.ungrouped_count}<label><Switch checked={presentation.show_ungrouped} onCheckedChange={(checked) => onpresentation({ ...presentation, show_ungrouped: checked })} />Show ungrouped</label>{/if}{#if original.focus_excluded.length}<button class="btn sm" type="button" onclick={() => selected = "focus-excluded"}>{original.focus_excluded.length} outside the focus</button>{/if}{#if original.memberships.unclassified?.length}<button class="btn sm" type="button" onclick={() => selected = "unclassified"}>{original.memberships.unclassified.length} {result.score_kind === "assignment" ? "unassigned" : "unclassified"}</button>{/if}</div>
  {#if !result.summaries.length}<div class="missing-cloud"><h3>{result.kind === "topics" ? original.summaries.length ? "No themes meet these settings" : "No themes found" : "No close groups found"}</h3><p>{result.kind === "topics" ? result.score_kind === "assignment" && !original.summaries.length ? "Inspect the unassigned dialogue, try a fixed theme count or choose a broader selection." : "Adjust qualification or focus settings, or inspect the excluded themes and their supporting dialogue." : "Inspect the ungrouped chats or adjust clustering settings."}</p><button class="btn" type="button" onclick={onsettings}>Refine settings</button></div>{/if}
  {#if result.provenance.sources.some((source) => source.coverage !== "complete")}<p class="notice">These results cover the indexed history available on the selected machines.</p>{/if}
  {#if result.coverage.sampled}<p class="notice">Analysed a repeatable sample of {result.coverage.attempted_units.toLocaleString()} from {result.coverage.eligible_units.toLocaleString()} eligible {result.unit}s.</p>{/if}
  {#if result.coverage.empty_units || result.coverage.unusable_units}<p class="notice">{result.coverage.empty_units + result.coverage.unusable_units} {result.unit}s had too little usable text for this analysis.</p>{/if}
  {#each result.warnings as warning (warning)}<p class="notice">{warning}</p>{/each}
  {#if result.summaries.length || result.kind === "clusters"}<div class="plot">
    <div class="plot-heading"><ToggleGroup.Root type="single" value={view} onValueChange={(value) => { if (value) view = value; }} aria-label="Themes chart"><ToggleGroup.Item value="main">{result.kind === "topics" ? "Word clouds" : result.charts.groups ? "Groups" : "Map"}</ToggleGroup.Item>{#if result.kind === "clusters" && result.charts.groups}<ToggleGroup.Item value="map">Map</ToggleGroup.Item>{/if}{#if result.kind === "topics"}<ToggleGroup.Item value="timeline">Over time</ToggleGroup.Item>{/if}<ToggleGroup.Item value="summary">Summary</ToggleGroup.Item></ToggleGroup.Root><div><button class="btn sm" type="button" disabled={!chart} onclick={() => void exportChart()}>SVG</button><button class="btn sm" type="button" disabled={!chart} onclick={exportTable}>CSV</button></div></div>
    <div class:theme-layout={cloud}>
      <div class="stage">
        {#if cloud && topic}<div class="stage-heading"><h3><i style:background={colors[topicIndex % colors.length]}></i>{topic.label}</h3><p>{amount(topic.value)}</p>{#if topic.qualification}<p>{topic.qualification.chats} supporting chats · {topic.qualification.days} active days · {topic.qualification.projects} projects{topic.qualification.status === "excluded" ? " · below qualification threshold" : ""}</p>{/if}</div>{/if}
        <div class:cloud-plot={cloud} bind:this={host}>
          {#if chart && mapped}{#key `${result.run_id}:${view}`}<ClusterMap {chart} chats={mapChatsByRow} unit={result.unit} title={chart.visualization?.title ?? "Related chats"} ongroup={(id) => selected = id} />{/key}
          {:else if chart && chart.visualization && nativeKind(chart.visualization.type)}<ChartView {points} kind={chart.visualization.type} title={chart.visualization.title ?? "Themes"} onselect={evidence} height={380} valueTitle={chart.visualization.y_title ?? ""} {...chart.visualization.color_domain ? { seriesOrder: chart.visualization.color_domain } : {}} />
          {:else if chart}<WordCloud words={words(chart)} title={chart.visualization?.title ?? "Themes"} onselect={evidence} height={330} color={colors[topicIndex % colors.length]} />
          {:else if cloud}<div class="missing-cloud"><p>This saved result has no term weights for a word cloud.</p><button class="btn" type="button" disabled={busy} onclick={() => onrefresh(result.provenance.request)}>Refresh themes</button></div>{/if}
        </div>
        {#if cloud && topic}
          {#if chart}<p class="caption">Word size shows the strength of association within this theme. Open Inspect chart values for all terms and weights.</p>{/if}
          {#if term}<p class="term-detail"><strong>{term.label}</strong><span>Term weight {term.value.toPrecision(3)}</span><button class="btn sm" type="button" onclick={() => activeTerm = null}>Clear</button></p>{/if}
          <div class="supporting"><div class="result-heading"><h4>Supporting {result.unit}s</h4><button class="btn sm" type="button" onclick={() => selected = activeTopic}>View all {supporting.length}<Icon icon={ArrowSquareOutIcon} size={14} /></button></div>
            {#each examples as member (`${member.ref.source_id}:${member.ref.chat_id}:${member.ref.turn_id ?? ""}`)}<a href={link(member)}><span>{member.title}</span><Icon icon={ArrowSquareOutIcon} size={14} /></a>{/each}
            {#if !examples.length}<p>No representative examples are available for this theme.</p>{/if}
          </div>
        {/if}
      </div>
      {#if cloud}<div class="cloud-selector"><ToggleGroup.Root type="single" value={activeTopic} onValueChange={(value) => { if (value) { activeTopic = value; activeTerm = null; } }} aria-label="Select a theme" class="theme-cards">
        {#each topics as item (item.id)}
          {@const index = result.summaries.findIndex((summary) => summary.id === item.id)}
          {@const thumbnail = result.charts[`wordcloud:${item.id}`]}
          <ToggleGroup.Item value={item.id} class="theme-card" aria-label={`${item.label}, ${amount(item.value)}${thumbnail ? ", top six terms" : ""}`} style={`--theme-color: ${colors[index % colors.length]}`}>
            <div class="cloud-thumbnail" aria-hidden="true">{#if thumbnail}<WordCloud words={words(thumbnail, 6)} title={`Top six terms for ${item.label}`} height={108} color={colors[index % colors.length]} />{:else}<span>{item.keywords.join(" · ") || item.label}</span>{/if}</div>
            <div class="card-label"><strong><i style:background={colors[index % colors.length]}></i>{item.label}</strong><span>{amount(item.value)}</span>{#if item.qualification?.status === "excluded"}<span>Below qualification threshold</span>{/if}</div>
          </ToggleGroup.Item>
        {/each}
      </ToggleGroup.Root></div>{/if}
    </div>
    {#if result.kind === "clusters" && view !== "summary"}<p class="caption">{#if view === "main" && result.charts.groups}Each point is a {result.unit}, arranged by group membership.{:else if result.projection && !result.projection.fitted}{result.projection.reason === "insufficient_units" ? "Too few chats or turns to position these points." : "The embeddings have too little variation to position these points."} Open a group to inspect its dialogue.{:else}Each point is a {result.unit}. Map distances are approximate.{/if}{#if sample} This map shows a repeatable sample of {sample.shown.toLocaleString()} of {sample.total.toLocaleString()} {result.unit}s.{/if}</p>{/if}
    {#each chart?.warnings ?? [] as warning (warning)}<p class="caption">{warning}</p>{/each}
  </div>{/if}
  {#if !cloud}<div class="groups">{#each result.summaries as group (group.id)}<button class="group" type="button" onclick={() => selected = group.id}><i style:background={colors[original.summaries.findIndex((summary) => summary.id === group.id) % colors.length]}></i><div><strong>{group.label}</strong><span>{result.kind === "topics" ? amount(group.value) : `${group.value} ${result.unit}s`}</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/each}{#if result.ungrouped_count}<button class="group" type="button" onclick={() => selected = "ungrouped"}><i style:background="var(--text-faint)"></i><div><strong>Ungrouped</strong><span>{result.ungrouped_count} {result.unit}s with no close group</span></div><Icon icon={ArrowSquareOutIcon} size={16} /></button>{/if}</div>{/if}
  {#if result.kind === "topics"}<p class="caption">{result.score_kind === "cosine_similarity" ? "A chat can match several categories. Counts show matches at your similarity threshold." : result.score_kind === "assignment" ? `Each ${result.unit} is assigned to at most one theme. Counts show assigned ${result.unit}s. Other dialogue remains unassigned.` : "A chat can contribute to several themes. Weighted counts show how its attention is shared."}</p>{/if}
  <p class="caption">Updated {new Date(result.provenance.executed_at).toLocaleString()}</p>
</section>

<Dialog.Root open={selected !== null} onOpenChange={(open) => { if (!open) selected = null; }}>
  <Dialog.Content class="w-[min(700px,96vw)] max-h-[90vh] overflow-auto p-6" aria-describedby={undefined}>
    <div class="result-heading"><Dialog.Title>{name}</Dialog.Title><Dialog.Close class="btn icon" aria-label="Close supporting chats"><Icon icon={XIcon} size={16} /></Dialog.Close></div>
    {#if selectedSummary?.qualification}<p>{selectedSummary.qualification.chats} chats · {selectedSummary.qualification.days} {supportDays(result.provenance.request)} · {selectedSummary.qualification.projects} projects{#if result.score_kind !== "assignment"} · minimum association {selectedSummary.qualification.threshold}{/if}</p>{#if selectedSummary.qualification.reasons.length}<p>Below the minimum for {selectedSummary.qualification.reasons.map((reason) => reason.replace("min_", "")).join(", ")}.</p>{/if}{/if}
    {#if selectedSummary?.signature}<form class="rename" onsubmit={(event) => { event.preventDefault(); renameSelected(); }}><label>Display name<input bind:value={rename} maxlength="200" required /></label><button class="btn" type="submit">Rename</button></form>{/if}
    {#if selectedSummary && result.kind === "topics" && result.score_kind !== "assignment"}<label class="weak"><Switch bind:checked={weak} />Include weaker associations</label>{/if}
    <p>{members.length} {selected === "focus-excluded" || selected === "unclassified" ? "" : "supporting "}{result.unit}s</p>
    <div class="evidence">{#each members as member (`${member.ref.source_id}:${member.ref.chat_id}:${member.ref.turn_id ?? ""}`)}<a href={link(member)}><span><strong>{member.title}</strong>{#if member.ref.turn_id}<small>Turn {member.ref.turn_id}</small>{/if}</span>{#if member.weight !== null}<span>{selected === "focus-excluded" || result.score_kind === "cosine_similarity" ? `Similarity ${member.weight.toFixed(3)}` : result.score_kind === "assignment" ? "Assigned" : `${Math.round(member.weight * 100)}%`}</span>{/if}<Icon icon={ArrowSquareOutIcon} size={16} /></a>{/each}</div>
    <div class="reanalyse"><button class="btn" type="button" disabled={!members.length} onclick={() => onanalyse(members, "topics")}>Find themes in these</button><button class="btn" type="button" disabled={!members.length} onclick={() => onanalyse(members, "clusters")}>Group these</button></div>
  </Dialog.Content>
</Dialog.Root>

{#if details}<ThemeDetails result={original} {timeZone} {previous} {presentation} clusterLayout={view === "map" || !result.charts.groups ? "map" : "groups"} onclose={() => details = false} />{/if}

<style>
  .results { display: grid; gap: 20px; min-width: 0; }
  .display-settings, .weak { display: flex; align-items: center; flex-wrap: wrap; gap: 14px; }
  .display-settings:empty { display: none; }
  .display-settings label { display: flex; align-items: center; gap: 8px; }
  .rename { display: flex; gap: 12px; align-items: end; margin: 18px 0; }
  .rename label { flex: 1; min-width: 0; }
  .result-heading, .scope, .plot-heading, .reanalyse { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .scope { border: var(--border-outline); border-radius: var(--radius-7); padding: 12px; font-size: 13px; }
  .scope > div, .plot-heading > div { display: flex; gap: 6px; }
  .scope > div { flex-wrap: wrap; min-width: 0; }
  .scope > span { min-width: 0; overflow-wrap: anywhere; }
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
  .supporting a span { flex: 1; min-width: 0; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 3; line-clamp: 3; overflow: hidden; }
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
  label { display: grid; gap: 6px; font-size: 13px; color: var(--text-muted); }
  input { padding: 10px; color: var(--text-body); background: var(--surface-field); border: var(--border-strong); border-radius: var(--radius-field); }
  @media (max-width: 900px) { .theme-layout { grid-template-columns: minmax(0, 1fr); } .cloud-selector { grid-row: 1; } .cloud-selector :global(.theme-cards) { display: flex; flex-wrap: nowrap; overflow-x: auto; padding: 3px; } .cloud-selector :global(.theme-card) { flex: 0 0 165px; } }
  @media (max-width: 600px) { .plot { padding: 10px; } .plot-heading { gap: 14px; } .reanalyse button { width: 100%; } .scope > div { width: 100%; } .stage-heading h3 { font-size: 21px; } }
</style>
