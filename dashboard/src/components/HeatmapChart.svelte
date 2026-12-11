<script lang="ts">
import { Axis, Chart, Svg } from "layerchart";
import * as Kit from "$lib/components/ui/chart";
import { type HeatmapGrid, heatmapShade } from "../lib/chartView";
import type { ChartPoint } from "../lib/insightChart";

// A heatmap on LayerChart's band scales: one cell per point at its label
// (columns) and series (rows), shaded from the empty grid's surface to the
// first chart colour by value.
let {
  grid,
  height,
  categoryLabel,
  ticks,
  oncell,
  onhover,
}: {
  grid: HeatmapGrid;
  height: number;
  categoryLabel: (label: string) => string;
  /** Column labels to name on the axis; all of them when absent. */
  ticks?: readonly string[] | undefined;
  oncell?: (point: ChartPoint) => void;
  onhover?: (point: ChartPoint | null) => void;
} = $props();

const longest = $derived(Math.max(0, ...grid.rows.map((row) => row.length)));
</script>

<Kit.Container config={{}} class="aspect-auto w-full" style="min-height: {height}px; height: {height}px">
  <Chart
    data={grid.cells}
    x="label"
    y="series"
    xDomain={[...grid.columns]}
    yDomain={[...grid.rows]}
    padding={{ left: Math.min(120, 12 + longest * 6.5), bottom: 24, top: 2, right: 2 }}
  >
    {#snippet children({ context })}
      <Svg>
        <Axis placement="left" format={categoryLabel} tickMarks={false} />
        <Axis placement="bottom" format={categoryLabel} tickMarks={false} tickOcclusion {...ticks ? { ticks: [...ticks] } : {}} />
        {#each grid.gaps as gap (`${gap.label}\u0000${gap.series}`)}
          {@const x = context.xScale(gap.label)}
          {@const y = context.yScale(gap.series)}
          {#if x !== undefined && y !== undefined}
            <rect x={x + 1} y={y + 1} width={Math.max(0, (context.xScale.bandwidth?.() ?? 0) - 2)} height={Math.max(0, (context.yScale.bandwidth?.() ?? 0) - 2)} rx="3" fill={heatmapShade(0, grid.max)} />
          {/if}
        {/each}
        {#each grid.cells as cell (cell.row)}
          {@const x = context.xScale(cell.label)}
          {@const y = context.yScale(cell.series)}
          {#if x !== undefined && y !== undefined}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (cells are chosen with a pointer; their values are listed beside the chart where choosing one acts) -->
            <rect
              class="cell"
              role="graphics-symbol"
              aria-label={`${categoryLabel(cell.label)}, ${cell.series}, ${cell.value.toLocaleString()}`}
              x={x + 1}
              y={y + 1}
              width={Math.max(0, (context.xScale.bandwidth?.() ?? 0) - 2)}
              height={Math.max(0, (context.yScale.bandwidth?.() ?? 0) - 2)}
              rx="3"
              fill={heatmapShade(cell.value, grid.max)}
              onpointerenter={() => onhover?.(cell)}
              onpointerleave={() => onhover?.(null)}
              onclick={() => oncell?.(cell)}
            />
          {/if}
        {/each}
      </Svg>
    {/snippet}
  </Chart>
</Kit.Container>

<style>
  .cell { cursor: pointer; }
</style>
