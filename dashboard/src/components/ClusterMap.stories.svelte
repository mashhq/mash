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
} from "../stories/fixtures";
import ClusterMap from "./ClusterMap.svelte";

function map(original: ThemeResult, layout: "groups" | "map" = "groups") {
  const result = presentThemes(completeClusterCharts(original), defaultThemePresentation());
  const chart = result.charts[layout];
  if (!chart) throw new Error(`The fixture has no ${layout} chart.`);
  return { chart, chats: mapChats(original, chartRows(chart)), unit: result.unit };
}
const many = map(themeClusterManyResult);
const { Story } = defineMeta({
  title: "Blocks/ClusterMap",
  component: ClusterMap,
  args: { ...many, ongroup: () => {} },
});
type Canvas = { canvasElement: HTMLElement };
/** Waits until the chart has drawn the view it was last given. */
async function settled(canvasElement: HTMLElement): Promise<void> {
  await waitFor(() => {
    if (!canvasElement.querySelector(".chart svg path[role='graphics-symbol']"))
      throw new Error("Waiting for the map");
    if (canvasElement.querySelector(".stage.moving")) throw new Error("Waiting for the view");
  });
}
/** Zooms in the way a reader does. */
async function zoomIn({ canvasElement }: Canvas): Promise<void> {
  await settled(canvasElement);
  const label = canvasElement.querySelector<SVGTextElement>(".chart svg .group_labels text");
  if (label) label.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  else
    for (let step = 0; step < 3; step += 1)
      canvasElement
        .querySelector<HTMLButtonElement>('button[aria-label="Zoom in"]')
        ?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  await waitFor(() => {
    if (canvasElement.querySelector("output")?.textContent === "100%")
      throw new Error("Waiting for the zoom");
  });
  await settled(canvasElement);
}
/** Selects the point nearest the middle of the frame. */
async function selectChat({ canvasElement }: Canvas): Promise<void> {
  await zoomIn({ canvasElement });
  const frame = canvasElement.querySelector(".stage")?.getBoundingClientRect();
  if (!frame) throw new Error("The map has no frame.");
  const distance = (point: Element) => {
    const box = point.getBoundingClientRect();
    return Math.hypot(
      box.x + box.width / 2 - (frame.x + frame.width / 2),
      box.y + box.height / 2 - (frame.y + frame.height / 2),
    );
  };
  const [nearest] = [
    ...canvasElement.querySelectorAll(".chart svg path[role='graphics-symbol']"),
  ].sort((a, b) => distance(a) - distance(b));
  nearest?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  await waitFor(() => {
    if (!canvasElement.querySelector(".chat")) throw new Error("Waiting for the chat");
  });
  await settled(canvasElement);
}
</script>
<Story name="Overview" />
<Story name="Zoomed into a group" play={zoomIn} />
<Story name="Selected chat" play={selectChat} />
<Story name="Semantic map" args={{ ...map(themeClusterManyResult, "map") }} />
<Story name="Semantic map selected chat" args={{ ...map(themeClusterManyResult, "map") }} play={selectChat} />
<Story name="Five thousand chats" args={{ ...map(themeClusterFleetResult()) }} />
<Story name="Selected chat without group actions" args={{ ongroup: null }} play={selectChat} />
<Story name="Few chats" args={{ ...map(themeClusterFewResult) }} />
<Story name="No data" args={{ chart: { ...many.chart, rows: [], vega: null, vega_lite: null }, chats: new Map() }} />
<Story name="Phone" tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
<Story name="Phone selected chat" play={selectChat} tags={["phone"]} globals={{ viewport: { value: "phone" } }} />
