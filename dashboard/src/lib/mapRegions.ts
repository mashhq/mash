import { parse, View } from "vega";
import { expressionInterpreter } from "vega-interpreter";
import type { MapChat } from "./clusterMap";
import { themedClusterRegions } from "./clusterRegions";
import type { Frame } from "./mapCamera";
import { colorIndex, type MapLabel, type MapLayout, mapColorCount, sizeTable } from "./mapLayout";
import type { VegaChartSpec } from "./vegaChart";

/**
 * Place the membership layout ("groups") with the shared layout definition
 * (`cluster_regions.json`), which Vega runs without drawing anything: each
 * group a packed region, its chats inside it, the ungrouped ones in a strip
 * along the bottom and every group's name low in its region.
 */
export async function regionLayout(
  spec: VegaChartSpec,
  chats: ReadonlyMap<number, MapChat>,
  host: HTMLElement,
  frame: Frame,
): Promise<MapLayout> {
  const themed = {
    ...themedClusterRegions(spec, host, frame.width, frame.height),
    height: frame.height,
  };
  const view = new View(parse(themed, undefined, { ast: true }), {
    expr: expressionInterpreter,
    renderer: "none",
  });
  try {
    await view.runAsync();
    const neutralTop = Number(view.signal("neutralTop"));
    type Placed = { row: number; x: number; y: number; r: number };
    const number = (value: unknown) => (typeof value === "number" ? value : Number.NaN);
    const read = (name: string, x: string, y: string, top = 0): Placed[] =>
      (view.data(name) as Record<string, unknown>[]).map((datum) => ({
        row: number(datum.__mash_row),
        x: number(datum[x]),
        y: number(datum[y]) + top,
        r: number(datum.point_r),
      }));
    const placed = [
      ...read("points", "point_x", "point_y"),
      ...read("ungrouped", "display_x", "display_y", neutralTop),
    ].filter((point) => Number.isFinite(point.x + point.y + point.r));
    const u = new Float32Array(placed.length);
    const v = new Float32Array(placed.length);
    const color = new Uint8Array(placed.length);
    for (const [index, point] of placed.entries()) {
      u[index] = (2 * point.x) / frame.width - 1;
      v[index] = 1 - (2 * point.y) / frame.height;
      color[index] = colorIndex(chats.get(point.row));
    }
    const { sizes, index } = sizeTable(placed.map((point) => point.r * 2));
    const groupColors = new Map([...chats.values()].map((chat) => [chat.group, chat.color]));
    const labels: MapLabel[] = (view.data("groups") as Record<string, unknown>[]).map((group) => {
      const id = String(group.__mash_group);
      const known = groupColors.get(id);
      return {
        group: id,
        text: String(group.__mash_label),
        u: (2 * number(group.region_x)) / frame.width - 1,
        // As before: low in the region, under its chats.
        v: 1 - (2 * (number(group.display_y) + number(group.display_r) * 0.5)) / frame.height,
        color: known == null ? null : known % mapColorCount,
        weight: number(group.__mash_size),
      };
    });
    if (placed.length > 0 && view.data("ungrouped").length)
      labels.push({
        group: "ungrouped",
        text: "Ungrouped",
        u: 0,
        v: 1 - (2 * (neutralTop - 12)) / frame.height,
        color: null,
        weight: 0,
      });
    return {
      rows: placed.map((point) => point.row),
      u,
      v,
      color,
      size: index,
      sizes,
      labels: labels.filter((label) => Number.isFinite(label.u + label.v)),
    };
  } finally {
    view.finalize();
  }
}
