<script module lang="ts">
import { defineMeta } from "@storybook/addon-svelte-csf";
import { waitFor } from "storybook/test";
import { completeClusterCharts, mapChats } from "../lib/clusterMap";
import { defaultThemePresentation } from "../lib/themeControls";
import { chartRows } from "../lib/themeGroups";
import { presentThemes } from "../lib/themePresentation";
import type { ThemeResult } from "../lib/themes";
import {
  themeClusterFewResult,
  themeClusterFleetResult,
  themeClusterManyResult,
  themeClusterSizedResult,
} from "../stories/fixtures";
import ClusterMap from "./ClusterMap.svelte";

function map(original: ThemeResult, layout: "groups" | "map" = "groups") {
  const result = presentThemes(completeClusterCharts(original), defaultThemePresentation());
  const chart = result.charts[layout];
  if (!chart) throw new Error(`The fixture has no ${layout} chart.`);
  return { chart, chats: mapChats(original, chartRows(chart)), unit: result.unit };
}
const many = map(themeClusterManyResult);
/** A chat of the first group, to show selected. */
const chosen = [...many.chats.values()].find((chat) => chat.color === 0)?.row ?? null;
const { Story } = defineMeta({
  title: "Blocks/ClusterMap",
  component: ClusterMap,
  args: { ...many, ongroup: () => {}, touch: false },
});
type Canvas = { canvasElement: HTMLElement };
/** Waits until the map has drawn and stopped moving. */
async function settled(canvasElement: HTMLElement): Promise<void> {
  await waitFor(
    () => {
      const stage = canvasElement.querySelector(".stage");
      if (!stage?.hasAttribute("data-map-ready")) throw new Error("Waiting for the map");
      if (stage.hasAttribute("data-gliding")) throw new Error("Waiting for the view");
      // Five thousand chats take a moment to lay out.
    },
    { timeout: 15_000 },
  );
}
/** Zooms into the first group by its name, the way a reader does. */
async function zoomIn({ canvasElement }: Canvas): Promise<void> {
  await settled(canvasElement);
  canvasElement.querySelector<HTMLButtonElement>(".stage .label")?.click();
  await waitFor(() => {
    if (canvasElement.querySelector(".stage")?.getAttribute("data-scale") === "1.00")
      throw new Error("Waiting for the zoom");
  });
  await settled(canvasElement);
}
/** Waits for the still picture a browser without WebGL gets. */
async function pictured({ canvasElement }: Canvas): Promise<void> {
  await waitFor(() => {
    if (!canvasElement.querySelector(".chart svg path")) throw new Error("Waiting for the picture");
  });
}
async function explore({ canvasElement }: Canvas): Promise<void> {
  await settled(canvasElement);
  canvasElement.querySelector<HTMLButtonElement>("button.explore")?.click();
  await waitFor(() => {
    if (!canvasElement.querySelector(".stage.exploring")) throw new Error("Waiting to explore");
  });
}
</script>
<Story name="Overview" play={({ canvasElement }) => settled(canvasElement)} />
<Story name="Few chats" args={{ ...map(themeClusterFewResult) }} play={({ canvasElement }) => settled(canvasElement)} />
<Story name="About 120 chats" args={{ ...map(themeClusterSizedResult(120)) }} play={({ canvasElement }) => settled(canvasElement)} />
<Story name="Two thousand chats" args={{ ...map(themeClusterSizedResult(2000), "map") }} play={({ canvasElement }) => settled(canvasElement)} />
<Story name="Five thousand chats" args={{ ...map(themeClusterFleetResult()) }} play={({ canvasElement }) => settled(canvasElement)} />
<Story name="Semantic map" args={{ ...map(themeClusterManyResult, "map") }} play={({ canvasElement }) => settled(canvasElement)} />
<Story name="Group selected" play={zoomIn} />
<Story name="Selected chat" args={{ selected: chosen }} play={zoomIn} />
<Story name="Semantic map selected chat" args={{ ...map(themeClusterManyResult, "map"), selected: chosen }} play={zoomIn} />
<Story name="Selected chat without group actions" args={{ ongroup: null, selected: chosen }} play={zoomIn} />
<Story name="Still picture without WebGL" args={{ still: true, selected: chosen }} play={pictured} />
<Story name="No data" args={{ chart: { ...many.chart, rows: [], vega: null, vega_lite: null }, chats: new Map() }} />
<Story name="Phone" args={{ touch: true }} play={({ canvasElement }) => settled(canvasElement)} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Phone selected chat" args={{ touch: true, selected: chosen }} play={zoomIn} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Phone tap to explore" args={{ touch: true }} play={explore} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
