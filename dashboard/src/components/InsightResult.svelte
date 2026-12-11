<script lang="ts">
import DownloadSimpleIcon from "phosphor-svelte/lib/DownloadSimpleIcon";
import Icon from "$lib/components/Icon.svelte";
import * as Select from "$lib/components/ui/select";
import * as ToggleGroup from "$lib/components/ui/toggle-group";
import { axisTitles, nativeKind, settingsFromSpec } from "../lib/chartView";
import { type ChartKind, type ChartSettings, chartPoints, csv } from "../lib/insightChart";
import type { InsightResult } from "../lib/insights";
import ChartView from "./ChartView.svelte";
import InsightChart from "./InsightChart.svelte";
import InsightTable from "./InsightTable.svelte";

let {
  result,
  onevidence,
  onsave,
  showLegend = true,
}: {
  result: InsightResult;
  onevidence?: (row: number) => void;
  onsave?: (settings: ChartSettings) => void;
  showLegend?: boolean;
} = $props();
let view = $state("chart");
let kind = $state<ChartKind>("bar");
let x = $state("");
let y = $state("");
let series = $state("");
let seen = $state<InsightResult | null>(null);
let downloadError = $state("");
let chartHost = $state<HTMLDivElement>();
const columns = $derived(result.columns.map((column) => column.name));
const choices = $derived([...new Set(columns)]);
// The result's own chart hint while the settings still describe it.
const hint = $derived.by(() => {
  const chart = result.visualization;
  if (!chart) return null;
  const own = settingsFromSpec(chart, result.columns, result.rows);
  return own.kind === kind && own.x === x && own.y === y && own.series === series ? chart : null;
});
const sharedSpec = $derived(
  hint && !nativeKind(kind) ? (result.vega ?? result.vega_lite ?? null) : null,
);
const settings = $derived({ kind, x, y, series, ...(hint ? { chart: hint } : {}) });
const points = $derived(chartPoints(columns, result.rows, settings));
const partial = $derived(
  result.provenance.sources.some((source) => source.coverage !== "complete"),
);
$effect(() => {
  if (seen === result) return;
  seen = result;
  const chart = result.visualization;
  ({ kind, x, y, series } = settingsFromSpec(chart, result.columns, result.rows));
  view = chart ? "chart" : "table";
});

function download(blob: Blob, name: string): void {
  const address = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = address;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(address), 1000);
}
function exportCsv(): void {
  download(
    new Blob([csv(columns, result.rows)], { type: "text/csv;charset=utf-8" }),
    "mash-insights.csv",
  );
}
function svgBlob(): Blob {
  const original = chartHost?.querySelector("svg");
  if (!original) throw new Error("Choose chart columns before exporting a chart.");
  const svg = original.cloneNode(true) as SVGSVGElement;
  const sourceNodes = [original, ...original.querySelectorAll("*")];
  const clonedNodes = [svg, ...svg.querySelectorAll("*")];
  for (const [index, node] of clonedNodes.entries()) {
    const source = sourceNodes[index];
    if (!source) continue;
    const computed = getComputedStyle(source);
    for (const name of ["fill", "stroke", "font-family", "font-size"])
      node.setAttribute(name, computed.getPropertyValue(name));
  }
  const namespace = "http://www.w3.org/2000/svg";
  const plot = document.createElementNS(namespace, "g");
  plot.setAttribute("transform", "translate(0 32)");
  plot.append(...Array.from(svg.childNodes));
  svg.append(plot);
  // Vega sets a view box; LayerChart draws at the element's own size.
  const width = original.viewBox.baseVal.width || original.clientWidth;
  const height = original.viewBox.baseVal.height || original.clientHeight;
  const textColor = getComputedStyle(document.documentElement).getPropertyValue("--text-body");
  const font = getComputedStyle(original).fontFamily;
  function caption(value: string, x: number, y: number): void {
    const text = document.createElementNS(namespace, "text");
    text.setAttribute("x", String(x));
    text.setAttribute("y", String(y));
    text.setAttribute("fill", textColor);
    text.setAttribute("font-family", font);
    text.setAttribute("font-size", "12");
    text.textContent = value;
    svg.append(text);
  }
  caption(result.visualization?.title ?? "Analysis results", 16, 20);
  let legendX = 16;
  let legendY = height + 54;
  const legend = chartHost?.querySelectorAll(".legend span") ?? [];
  for (const entry of legend) {
    const label = entry.textContent ?? "";
    const labelWidth = label.length * 7 + 34;
    if (legendX > 16 && legendX + labelWidth > width - 16) {
      legendX = 16;
      legendY += 24;
    }
    const swatch = document.createElementNS(namespace, "rect");
    swatch.setAttribute("x", String(legendX));
    swatch.setAttribute("y", String(legendY - 9));
    swatch.setAttribute("width", "9");
    swatch.setAttribute("height", "9");
    swatch.setAttribute("rx", "2");
    const marker = entry.querySelector("i");
    swatch.setAttribute("fill", marker ? getComputedStyle(marker).backgroundColor : textColor);
    svg.append(swatch);
    caption(label, legendX + 15, legendY);
    legendX += labelWidth;
  }
  const exportHeight = legend.length ? legendY + 16 : height + 32;
  svg.setAttribute("viewBox", `0 0 ${width} ${exportHeight}`);
  svg.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  svg.setAttribute("width", "1200");
  svg.setAttribute("height", String(Math.round((1200 * exportHeight) / width)));
  svg.style.background = getComputedStyle(document.documentElement).getPropertyValue(
    "--surface-page",
  );
  return new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml" });
}
async function exportChart(format: "svg" | "png"): Promise<void> {
  downloadError = "";
  try {
    const blob = svgBlob();
    if (format === "svg") {
      download(blob, "mash-insights.svg");
      return;
    }
    const image = new Image();
    const address = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(await blob.text())}`;
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => {
        image.src = "";
        reject(new Error("The chart image took too long to render. Try exporting SVG."));
      }, 10_000);
      image.onload = () => {
        clearTimeout(timer);
        resolve();
      };
      image.onerror = () => {
        clearTimeout(timer);
        reject(new Error("The chart image could not be rendered. Try exporting SVG."));
      };
      image.src = address;
    });
    const canvas = document.createElement("canvas");
    canvas.width = 1200;
    canvas.height = image.naturalHeight;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("This browser cannot export PNG images.");
    context.fillStyle = getComputedStyle(document.documentElement).getPropertyValue(
      "--surface-page",
    );
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(image, 0, 0);
    const png = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
    if (!png) throw new Error("The chart could not be exported.");
    download(png, "mash-insights.png");
  } catch (error) {
    downloadError = error instanceof Error ? error.message : "Export failed.";
  }
}
</script>

<section class="result">
  <header>
    <ToggleGroup.Root type="single" value={view} onValueChange={(next) => { if (next) view = next; }} aria-label="Result view">
      <ToggleGroup.Item value="chart">Chart</ToggleGroup.Item><ToggleGroup.Item value="table">Table</ToggleGroup.Item><ToggleGroup.Item value="query">Query</ToggleGroup.Item><ToggleGroup.Item value="sources">Sources</ToggleGroup.Item>
    </ToggleGroup.Root>
    <div class="actions">
      <button class="btn sm" type="button" onclick={exportCsv}><Icon icon={DownloadSimpleIcon} size={14} />CSV</button>
      {#if view === "chart"}<button class="btn sm" type="button" onclick={() => void exportChart("svg")}>SVG</button><button class="btn sm" type="button" onclick={() => void exportChart("png")}>PNG</button>{/if}
      {#if onsave}<button class="btn sm" type="button" onclick={() => onsave?.(settings)}>Save report</button>{/if}
    </div>
  </header>
  {#if result.truncated}<p class="notice">Showing the bounded result. Add filters or aggregate further to include the full analysis in a smaller table.</p>{/if}
  {#if partial}<p class="notice">Source coverage is partial or unknown. Counts reflect the available indexed history.</p>{/if}
  {#each result.warnings as warning (warning)}<p class="notice">{warning}</p>{/each}
  {#if result.rows.length === 0}<div class="empty"><h3>No matching results</h3><p>Try a wider date range or remove a filter.</p></div>
  {:else if view === "chart"}
    <h3>{result.visualization?.title ?? "Analysis results"}</h3>
    {#if kind !== "pie" && kind !== "donut" && kind !== "histogram"}
    <details class="appearance"><summary>Chart settings</summary><div class="chart-options">
      <label>Chart<Select.Root type="single" value={kind} onValueChange={(value) => { if (value === "bar" || value === "stacked_bar" || value === "line" || value === "scatter" || value === "heatmap") kind = value; }}><Select.Trigger aria-label="Chart type">{kind.replaceAll("_", " ")}</Select.Trigger><Select.Content>{#each ["bar", "stacked_bar", "line", "scatter", "heatmap"] as choice (choice)}<Select.Item value={choice} label={choice.replaceAll("_", " ")} />{/each}</Select.Content></Select.Root></label>
      <label>Horizontal<Select.Root type="single" bind:value={x}><Select.Trigger aria-label="Horizontal axis">{x}</Select.Trigger><Select.Content>{#each choices as column (column)}<Select.Item value={column} label={column} />{/each}</Select.Content></Select.Root></label>
      <label>Value<Select.Root type="single" bind:value={y}><Select.Trigger aria-label="Value axis">{y || "Choose column"}</Select.Trigger><Select.Content>{#each choices as column (column)}<Select.Item value={column} label={column} />{/each}</Select.Content></Select.Root></label>
      <label>Split by<Select.Root type="single" bind:value={series}><Select.Trigger aria-label="Chart series">{series || "None"}</Select.Trigger><Select.Content><Select.Item value="" label="None" />{#each choices as column (column)}<Select.Item value={column} label={column} />{/each}</Select.Content></Select.Root></label>
    </div></details>
    {/if}
    <div bind:this={chartHost}>
      {#if nativeKind(kind)}
        <ChartView {points} {kind} {showLegend} title={result.visualization?.title ?? "Analysis results"} horizontal={hint?.orientation === "horizontal"} valueTitle={axisTitles(hint).value} categoryTitle={axisTitles(hint).category} {...hint?.color_domain ? { seriesOrder: hint.color_domain } : {}} {...onevidence ? { onselect: onevidence } : {}} />
      {:else}
        <InsightChart {points} {kind} {showLegend} spec={sharedSpec} title={result.visualization?.title ?? "Analysis results"} {...onevidence ? { onselect: onevidence } : {}} />
      {/if}
    </div>
  {:else if view === "table"}<InsightTable {result} {...onevidence ? { onselect: onevidence } : {}} />
  {:else if view === "query"}<pre>{result.provenance.sql}</pre><h3>Bound parameters</h3><pre>{JSON.stringify(result.provenance.parameters, null, 2)}</pre>
  {:else}
    <p>Run {new Date(result.provenance.executed_at).toLocaleString()}</p>
    <p class="revision">History revision <code>{result.provenance.source_revision}</code></p>
    <ul>{#each result.provenance.sources as source (source.id)}<li><strong>{source.node}</strong><span>Revision {source.revision} · {source.coverage} coverage</span></li>{/each}</ul>
  {/if}
  {#if downloadError}<p role="alert">{downloadError}</p>{/if}
  <footer>{result.rows.length.toLocaleString()} rows · Refreshed {new Date(result.provenance.executed_at).toLocaleString()}</footer>
</section>

<style>
  .result { min-width: 0; border: var(--border-outline); border-radius: var(--radius-box); padding: 20px; background: var(--surface-rail); }
  header, .actions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  header { justify-content: space-between; margin-bottom: 20px; }
  .chart-options { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; margin-bottom: 16px; }
  .appearance { margin-bottom: 12px; }
  .appearance summary { font-size: 11px; color: var(--text-muted); cursor: pointer; margin-bottom: 12px; }
  label { display: flex; flex-direction: column; gap: 5px; font-size: 11px; color: var(--text-muted); min-width: 0; }
  pre { background: var(--surface-well); padding: 14px; border-radius: var(--radius-4); overflow: auto; font: 12px/1.7 var(--type-mono); }
  h3 { font-size: 14px; }
  p, footer, li { font-size: 12px; color: var(--text-muted); }
  .notice { padding: 10px 12px; background: var(--surface-muted); border-radius: var(--radius-3); }
  .empty { padding: 50px 10px; text-align: center; }
  footer { margin-top: 20px; border-top: var(--border-divider); padding-top: 12px; }
  ul { list-style: none; padding: 0; }
  li { display: flex; justify-content: space-between; gap: 12px; padding: 12px 0; border-bottom: var(--border-divider); }
  .revision { overflow-wrap: anywhere; }
  @media (max-width: 600px) { .result { padding: 12px; } .chart-options { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
</style>
