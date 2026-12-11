import { loader } from "vega";
import embed from "vega-embed";
import { expressionInterpreter } from "vega-interpreter";
import { themedSpec, type VegaChartSpec } from "./vegaChart";

/**
 * A chart drawn as SVG without showing it: the map is drawn with WebGL, so
 * its SVG export is the same chart drawn by Vega, whole and unzoomed.
 */
export async function chartSvg(
  spec: VegaChartSpec,
  host: HTMLElement,
  width: number,
  height: number,
): Promise<SVGSVGElement | null> {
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
