<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { BarChart } from "layerchart";
import * as Chart from "./index";

// The kit's chart frame and tooltip over LayerChart. Dashboard charts go
// through ChartView, which builds on these; this shows the kit piece alone.
const config = {
  codex: { label: "Codex", color: "var(--chart-1)" },
  claude: { label: "Claude Code", color: "var(--chart-2)" },
} satisfies Chart.ChartConfig;
const data = [
  { week: "W1", codex: 12, claude: 8 },
  { week: "W2", codex: 18, claude: 5 },
  { week: "W3", codex: 9, claude: 14 },
];
const { Story } = defineMeta({ title: "Kit/Chart" });
</script>

<Story name="Stacked bars with tooltip" asChild>
  <div class="frame">
    <Chart.Container {config} class="aspect-auto h-[220px] min-h-[220px] w-full">
      <BarChart
        {data}
        x="week"
        seriesLayout="stack"
        legend
        series={[
          { key: "codex", label: config.codex.label, color: config.codex.color },
          { key: "claude", label: config.claude.label, color: config.claude.color },
        ]}
      >
        {#snippet tooltip()}<Chart.Tooltip />{/snippet}
      </BarChart>
    </Chart.Container>
  </div>
</Story>

<style>
  .frame { width: 480px; padding: 16px; }
</style>
