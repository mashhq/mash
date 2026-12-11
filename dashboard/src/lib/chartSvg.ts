import type { VegaChartSpec } from "./vegaChart";

/** Presentation the page's stylesheets give a chart, written onto its exported copy. */
const presentation = [
  "fill",
  "fill-opacity",
  "stroke",
  "stroke-opacity",
  "stroke-width",
  "stroke-dasharray",
  "opacity",
  "font-family",
  "font-size",
  "font-weight",
] as const;

/**
 * A copy of a drawn chart that keeps its look outside the page: the charts
 * take their colours from the theme's CSS variables and classes, which a
 * saved SVG file does not have, so each element's computed style is written
 * onto the copy.
 */
export function inlinedSvg(original: SVGSVGElement): SVGSVGElement {
  const svg = original.cloneNode(true) as SVGSVGElement;
  const sources = [original, ...original.querySelectorAll("*")];
  const copies = [svg, ...svg.querySelectorAll("*")];
  for (const [index, node] of copies.entries()) {
    const source = sources[index];
    if (!source) continue;
    const computed = getComputedStyle(source);
    // Inline styles outrank attributes, and may name a variable themselves.
    const style = (node as SVGElement).style;
    for (const name of presentation) {
      const value = computed.getPropertyValue(name);
      if (value) style.setProperty(name, value);
    }
    node.removeAttribute("class");
  }
  svg.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  if (!svg.getAttribute("viewBox")) {
    const { width, height } = original.getBoundingClientRect();
    svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  }
  return svg;
}

/**
 * A chart drawn as SVG without showing it: the cluster map is drawn with
 * WebGL, so its SVG export is the same chart drawn by Vega, whole and
 * unzoomed. Vega is loaded only for this.
 */
export async function vegaSvg(
  spec: VegaChartSpec,
  host: HTMLElement,
  width: number,
  height: number,
): Promise<SVGSVGElement | null> {
  const [{ loader }, { default: embed }, { expressionInterpreter }, { themedSpec }] =
    await Promise.all([
      import("vega"),
      import("vega-embed"),
      import("vega-interpreter"),
      import("./vegaChart"),
    ]);
  const local = loader();
  local.load = async () => {
    throw new Error("Charts use inline data only.");
  };
  local.sanitize = async () => {
    throw new Error("External chart resources are disabled.");
  };
  const result = await embed(
    document.createElement("div"),
    themedSpec(spec, host, width, height, false),
    {
      actions: false,
      renderer: "none",
      loader: local,
      ast: true,
      expr: expressionInterpreter,
      defaultStyle: false,
      tooltip: false,
    },
  );
  try {
    const text = await result.view.toSVG();
    const svg = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
    return svg instanceof SVGSVGElement ? svg : null;
  } finally {
    result.finalize();
  }
}
