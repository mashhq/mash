import type { MapChat } from "./clusterMap";
import { type Frame, toScreen, wholeMap } from "./mapCamera";
import { type MapLayout, mapColorCount, placeLabels, semanticLayout } from "./mapLayout";
import { regionLayout } from "./mapRegions";
import { fitName } from "./mapRender";
import { chartRows } from "./themeGroups";
import type { ThemeChart } from "./themeTypes";

const svgNs = "http://www.w3.org/2000/svg";

/** A cluster chart's layout: the membership regions for a `groups` chart, else the semantic map. */
export function chartLayout(
  chart: ThemeChart,
  chats: ReadonlyMap<number, MapChat>,
  frame: Frame,
): MapLayout | null {
  const values = chartRows(chart);
  return chart.visualization?.layout === "regions"
    ? regionLayout(values, chats, frame)
    : semanticLayout(values, chats, frame);
}

/**
 * The whole map as SVG, as deck.gl draws it unzoomed: its points and the
 * group names that fit. A browser without WebGL shows it as a still picture,
 * and the SVG export saves it. Colours and the face are read from the
 * theme's roles on `host` and written as values, so a saved copy keeps them.
 * Each point carries its row identity (`data-row`).
 */
export function mapSvg(
  layout: MapLayout,
  frame: Frame,
  host: Element,
  chats: ReadonlyMap<number, MapChat>,
  title: string,
): SVGSVGElement {
  const styles = getComputedStyle(host);
  const role = (name: string) => styles.getPropertyValue(name).trim();
  const colors = Array.from({ length: mapColorCount }, (_, index) => role(`--chart-${index + 1}`));
  const faint = role("--text-faint");
  const ground = role("--surface-well");
  const family = role("--type-sans") || "sans-serif";
  const svg = element("svg", {
    width: frame.width,
    height: frame.height,
    viewBox: `0 0 ${frame.width} ${frame.height}`,
    role: "img",
    "aria-label": title,
    "font-family": family,
  });
  const points = element("g", { class: "points" });
  for (const [index, row] of layout.rows.entries()) {
    const at = toScreen(wholeMap, frame, layout.u[index] ?? 0, layout.v[index] ?? 0);
    const color = layout.color[index] ?? mapColorCount;
    const chat = chats.get(row);
    points.append(
      element("circle", {
        cx: round(at.x),
        cy: round(at.y),
        r: round((layout.sizes[layout.size[index] ?? 0] ?? 4) / 2),
        fill: colors[color] ?? faint,
        "fill-opacity": color < mapColorCount ? 0.92 : 0.7,
        role: "graphics-symbol",
        "aria-label": chat ? `${chat.title}, ${chat.label}` : `Item ${row}`,
        "data-row": row,
      }),
    );
  }
  svg.append(points);
  const measurer = document.createElement("canvas").getContext("2d");
  if (measurer) measurer.font = `600 13px ${family}`;
  const measure = (text: string) => measurer?.measureText(text).width ?? text.length * 7.5;
  const widest = Math.min(200, frame.width * 0.42);
  const names = element("g", {
    class: "names",
    "font-weight": 600,
    "text-anchor": "middle",
    "dominant-baseline": "central",
    stroke: ground,
    "stroke-width": 3,
    "paint-order": "stroke",
  });
  for (const placed of placeLabels(layout.labels, wholeMap, frame, measure)) {
    const name = element("text", {
      x: round(placed.x),
      y: round(placed.y),
      "font-size": placed.small ? 11 : 13,
      fill: placed.label.color === null ? faint : (colors[placed.label.color] ?? faint),
    });
    name.textContent = fitName(placed.label.text, widest, measure);
    names.append(name);
  }
  svg.append(names);
  return svg;
}

function element<K extends keyof SVGElementTagNameMap>(
  name: K,
  attributes: Readonly<Record<string, string | number>>,
): SVGElementTagNameMap[K] {
  const node = document.createElementNS(svgNs, name);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, String(value));
  return node;
}

function round(value: number): number {
  return Math.round(value * 100) / 100;
}
