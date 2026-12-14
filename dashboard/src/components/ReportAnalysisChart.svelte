<script lang="ts">
import * as Select from "$lib/components/ui/select";
import { nativeKind } from "../lib/chartView";
import { completeClusterCharts, mapChats } from "../lib/clusterMap";
import { chartPoints } from "../lib/insightChart";
import type { ThemePresentation } from "../lib/themeControls";
import { chartRows } from "../lib/themeGroups";
import { presentThemes } from "../lib/themePresentation";
import type { ThemeResult } from "../lib/themeTypes";
import { cloudWords } from "../lib/wordcloud";
import ChartView from "./ChartView.svelte";
import ClusterMap from "./ClusterMap.svelte";
import WordCloud from "./WordCloud.svelte";

let { result, presentation }: { result: ThemeResult; presentation: ThemePresentation } = $props();
const shown = $derived(presentThemes(completeClusterCharts(result), presentation));
const choices = $derived(Object.entries(shown.charts).filter(([, chart]) => chart.visualization));
let selected = $state("");
const name = $derived(
  choices.some(([id]) => id === selected)
    ? selected
    : shown.kind === "clusters" && shown.charts.map
      ? "map"
      : (choices[0]?.[0] ?? ""),
);
const chart = $derived(shown.charts[name]);
const hint = $derived(chart?.visualization);
const points = $derived(
  chart && hint
    ? chartPoints(
        chart.columns.map((column) => column.name),
        chart.rows,
        { kind: hint.type, x: hint.x, y: hint.y ?? "", series: hint.color ?? "" },
      )
    : [],
);
const chats = $derived(chart ? mapChats(shown, chartRows(chart)) : new Map());
</script>

<div class="analysis-chart">
  {#if choices.length > 1}
    <Select.Root type="single" value={name} onValueChange={(value) => selected = value}>
      <Select.Trigger aria-label="Chart view">{hint?.title ?? name}</Select.Trigger>
      <Select.Content>{#each choices as [id, item] (id)}<Select.Item value={id} label={item.visualization?.title ?? id} />{/each}</Select.Content>
    </Select.Root>
  {/if}
  {#if chart && hint}
    {#if name === "map" || name === "groups"}
      <ClusterMap {chart} {chats} unit={shown.unit} title={hint.title ?? "Related chats"} />
    {:else if nativeKind(hint.type)}
      <ChartView {points} kind={hint.type} title={hint.title ?? "Analysis"} height={320} valueTitle={hint.y_title ?? ""} {...hint.color_domain ? { seriesOrder: hint.color_domain } : {}} />
    {:else}
      <WordCloud words={cloudWords(chart.columns, chart.rows, hint)} title={hint.title ?? "Topics"} height={320} />
    {/if}
  {:else}<p>No chart was produced for this selection.</p>{/if}
  {#each shown.warnings as warning (warning)}<p>{warning}</p>{/each}
</div>

<style>
  .analysis-chart { display: grid; gap: 12px; min-width: 0; }
  p { margin: 0; color: var(--text-muted); font-size: 12px; line-height: 1.5; }
</style>
