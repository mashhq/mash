<script lang="ts">
import { agents } from "../lib/agents";
import { type ChartKind, type ChartPoint, chartDomain } from "../lib/insightChart";

let {
  points,
  kind = "bar",
  title,
  onselect,
  showLegend = true,
}: {
  points: readonly ChartPoint[];
  kind?: ChartKind;
  title: string;
  onselect?: (row: number) => void;
  showLegend?: boolean;
} = $props();
const sums = $derived(
  [...new Set(points.map((point) => point.label))].flatMap((label) =>
    [-1, 1].map((sign) => ({
      label,
      series: "total",
      row: 0,
      value: points
        .filter((point) => point.label === label && (point.value < 0 ? -1 : 1) === sign)
        .reduce((total, point) => total + point.value, 0),
    })),
  ),
);
const domain = $derived(chartDomain(kind === "stacked_bar" ? sums : points));
const labels = $derived([...new Set(points.map((point) => point.label))]);
const series = $derived([...new Set(points.map((point) => point.series))].sort());
let measuredWidth = $state(800);
const width = $derived(Math.max(300, Math.min(800, measuredWidth)));
const height = 280;
const left = $derived(kind === "heatmap" ? 110 : 64);
const bottom = 40;
const plotWidth = $derived(width - left - 16);
const plotHeight = height - bottom - 16;
const numericX = $derived(
  kind === "scatter" &&
    labels.every((label) => label.trim() !== "" && Number.isFinite(Number(label))),
);
const minX = $derived(Math.min(...labels.map(Number)));
const maxX = $derived(Math.max(...labels.map(Number)));
const x = (label: string) =>
  numericX
    ? left + 10 + ((Number(label) - minX) / (maxX - minX || 1)) * (plotWidth - 20)
    : left + ((labels.indexOf(label) + 0.5) * plotWidth) / Math.max(1, labels.length);
const y = (value: number) => 16 + ((domain.max - value) / (domain.max - domain.min)) * plotHeight;
const colors = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
  "var(--chart-6)",
];
const color = (index: number) => colors[index % colors.length];
const tickStep = $derived(
  points.every((point) => Number.isInteger(point.value))
    ? Math.max(1, Math.ceil((domain.max - domain.min) / 4))
    : (domain.max - domain.min) / 4,
);
const ticks = $derived(
  Array.from(
    { length: Math.floor((domain.max - domain.min) / tickStep) + 1 },
    (_, index) => domain.min + index * tickStep,
  ),
);
function stackedStart(point: ChartPoint): number {
  return points
    .filter(
      (other) =>
        other.label === point.label &&
        other.value < 0 === point.value < 0 &&
        series.indexOf(other.series) < series.indexOf(point.series),
    )
    .reduce((total, other) => total + other.value, 0);
}
function labelText(label: string): string {
  const names: Readonly<Record<string, string>> = Object.fromEntries(
    Object.entries(agents).map(([key, value]) => [key, value.name]),
  );
  if (names[label]) return names[label];
  if (/^\d{4}-\d{2}-\d{2}$/.test(label))
    return new Date(label).toLocaleDateString(undefined, {
      month: "short",
      day: "numeric",
      timeZone: "UTC",
    });
  return label.length > 14 ? `${label.slice(0, 12)}…` : label;
}
const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });
</script>

<figure aria-label={title} bind:clientWidth={measuredWidth}>
  {#if points.length === 0}
    <div class="empty">Choose a numeric column to draw a chart.</div>
  {:else}
    <svg viewBox="0 0 {width} {height}" role="img" aria-label={title}>
      <title>{title}</title>
      {#if kind !== "heatmap"}{#each ticks as value (value)}
        <line x1={left} x2={width - 16} y1={y(value)} y2={y(value)} class="grid" />
        <text x={left - 10} y={y(value) + 4} text-anchor="end">{compact.format(value)}</text>
      {/each}{:else}{#each series as name, index (name)}<text x={left - 10} y={16 + (index + 0.5) * plotHeight / series.length} text-anchor="end">{labelText(name)}</text>{/each}{/if}
      {#each labels as label, index (label)}
        {#if index % Math.max(1, Math.ceil(labels.length / Math.max(2, Math.floor(plotWidth / 90)))) === 0}
          <text x={x(label)} y={height - 12} text-anchor="middle">{labelText(label)}</text>
        {/if}
      {/each}
      {#if kind === "line"}
        {#each series as name, index (name)}
          <polyline points={points.filter((point) => point.series === name).map((point) => `${x(point.label)},${y(point.value)}`).join(" ")} fill="none" stroke={color(index)} stroke-width="2.5" />
        {/each}
      {/if}
      {#each points as point (point.row)}
        {@const seriesIndex = series.indexOf(point.series)}
        {@const barWidth = Math.max(1, plotWidth / Math.max(1, labels.length) / Math.max(1, series.length) * 0.72)}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex (the conditional button role and keyboard handler are enabled together) -->
        <g role={onselect ? "button" : undefined} tabindex={onselect ? 0 : undefined} aria-label={`${point.label}, ${point.series}, ${point.value}`} onclick={() => onselect?.(point.row)} onkeydown={(event) => { if (onselect && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); onselect(point.row); } }} class:interactive={!!onselect}>
          <title>{point.label} · {point.series} · {point.value.toLocaleString()}</title>
          {#if kind === "stacked_bar"}
            <rect x={x(point.label) - plotWidth / labels.length * 0.28} y={Math.min(y(stackedStart(point)), y(stackedStart(point) + point.value))} width={plotWidth / labels.length * 0.56} height={Math.max(1, Math.abs(y(stackedStart(point)) - y(stackedStart(point) + point.value)))} fill={color(seriesIndex)} />
          {:else if kind === "bar"}
            <rect x={x(point.label) + (seriesIndex - series.length / 2) * barWidth} y={Math.min(y(0), y(point.value))} width={barWidth} height={Math.max(1, Math.abs(y(0) - y(point.value)))} fill={color(seriesIndex)} rx="2" />
          {:else if kind === "heatmap"}
            <rect x={x(point.label) - plotWidth / labels.length / 2 + 2} y={16 + seriesIndex * plotHeight / series.length} width={Math.max(1, plotWidth / labels.length - 4)} height={Math.max(1, plotHeight / series.length - 4)} fill={color(seriesIndex)} opacity={0.15 + 0.85 * (point.value - domain.min) / (domain.max - domain.min)} />
          {:else}
            <circle cx={x(point.label)} cy={y(point.value)} r="4" fill={color(seriesIndex)} />
          {/if}
        </g>
      {/each}
    </svg>
    {#if showLegend}<figcaption>
      {#each series as name, index (name)}<span><i style:background={color(index)}></i>{labelText(name)}</span>{/each}
    </figcaption>{/if}
    {#if onselect}
      <details><summary>Inspect chart values</summary><div class="values">
        {#each points as point (point.row)}
          <button type="button" onclick={() => onselect?.(point.row)}>{point.label} · {point.series}<strong>{point.value.toLocaleString()}</strong></button>
        {/each}
      </div></details>
    {/if}
  {/if}
</figure>

<style>
  figure { margin: 0; min-width: 0; }
  svg { display: block; width: 100%; min-height: 180px; }
  text { fill: var(--text-muted); font: 11px var(--type-sans); }
  .grid { stroke: var(--line-divider); }
  .interactive { cursor: pointer; }
  .interactive:hover, .interactive:focus { filter: brightness(1.2); outline: none; stroke: var(--text-strong); stroke-width: 1.5px; }
  figcaption { display: flex; justify-content: center; flex-wrap: wrap; gap: 16px; font-size: 12px; color: var(--text-muted); }
  figcaption span { display: flex; align-items: center; gap: 6px; }
  i { width: 9px; height: 9px; border-radius: var(--radius-1); }
  details { margin-top: 16px; font-size: 12px; color: var(--text-muted); }
  summary { cursor: pointer; }
  .values { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 4px; max-height: 240px; overflow: auto; margin-top: 8px; }
  .values button { display: flex; justify-content: space-between; gap: 12px; text-align: left; padding: 8px; border: var(--border-outline); border-radius: var(--radius-3); background: var(--surface-raised); color: var(--text-body); }
  .values button:hover { background: var(--surface-hover); }
  .empty { display: grid; place-items: center; min-height: 230px; color: var(--text-muted); }
</style>
