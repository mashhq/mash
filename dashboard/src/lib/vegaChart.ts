import type { Spec } from "vega";
import type { TopLevelSpec } from "vega-lite";
import { agents } from "./agents";
import type { ChartKind, ChartPoint } from "./insightChart";

export type VegaChartSpec = Readonly<Record<string, unknown>>;

export function parseVegaChart(value: unknown): VegaChartSpec | null {
  if (value == null) return null;
  if (typeof value !== "object" || Array.isArray(value))
    throw new Error("Mash returned an invalid chart definition.");
  const spec = value as Record<string, unknown>;
  if (
    (typeof spec.$schema !== "string" ||
      !/^https:\/\/vega\.github\.io\/schema\/vega-lite\/v[56](?:\.\d+\.\d+)?\.json$/.test(
        spec.$schema,
      )) &&
    spec.$schema !== "https://vega.github.io/schema/vega/v5.json"
  )
    throw new Error("This chart needs a supported Vega or Vega-Lite definition.");
  function inspect(value: unknown): void {
    if (!value || typeof value !== "object") return;
    if (Array.isArray(value)) {
      for (const child of value) inspect(child);
      return;
    }
    for (const [key, child] of Object.entries(value)) {
      if (["url", "href", "image"].includes(key))
        throw new Error("Mash charts cannot load external resources or navigate to links.");
      if (key !== "values") inspect(child);
    }
  }
  inspect(spec);
  return spec;
}

/** Local chart settings and model-produced measurements also use Vega-Lite. */
export function pointSpec(points: readonly ChartPoint[], kind: ChartKind): VegaChartSpec | null {
  if (kind === "wordcloud") return null;
  const labelExpr = `${JSON.stringify(Object.fromEntries(Object.entries(agents).map(([id, agent]) => [id, agent.name])))}[datum.label] || datum.label`;
  const x = {
    field: "label",
    type:
      kind === "scatter" && points.every((point) => Number.isFinite(Number(point.label)))
        ? "quantitative"
        : "nominal",
    sort: null,
    axis: { title: null, labelAngle: 0, labelOverlap: "greedy", labelLimit: 110 },
  };
  return {
    $schema: "https://vega.github.io/schema/vega-lite/v5.json",
    data: {
      values: points.map((point) => ({
        ...point,
        label: x.type === "quantitative" ? Number(point.label) : point.label,
      })),
    },
    mark: {
      type:
        kind === "heatmap"
          ? "rect"
          : kind === "scatter"
            ? "point"
            : kind === "stacked_bar"
              ? "bar"
              : kind === "stacked_area"
                ? "area"
                : kind,
      tooltip: true,
      ...(kind === "line" ? { point: true } : {}),
    },
    encoding:
      kind === "heatmap"
        ? {
            x,
            y: { field: "series", type: "nominal", title: null },
            color: { field: "value", type: "quantitative", title: null },
          }
        : {
            x,
            y: {
              field: "value",
              type: "quantitative",
              title: null,
              stack: kind === "stacked_bar" || kind === "stacked_area" ? "zero" : null,
            },
            color: { field: "series", type: "nominal", title: null, legend: { labelExpr } },
            ...(kind === "bar" ? { xOffset: { field: "series" } } : {}),
          },
  };
}

export function themedSpec(
  spec: VegaChartSpec,
  host: HTMLElement,
  width: number,
  height: number,
  showLegend: boolean,
  accentIndex?: number,
): TopLevelSpec | Spec {
  if (spec.$schema === "https://vega.github.io/schema/vega/v5.json")
    return themedWordcloud(spec, host, width, height, accentIndex);
  const mark =
    typeof spec.mark === "object" && spec.mark !== null ? spec.mark : { type: spec.mark };
  const type = "type" in mark ? mark.type : undefined;
  if (
    type !== "bar" &&
    type !== "line" &&
    type !== "area" &&
    type !== "point" &&
    type !== "rect" &&
    type !== "circle"
  )
    throw new Error("This chart has an unsupported mark.");
  const data = spec.data;
  if (!data || typeof data !== "object" || !("values" in data) || !Array.isArray(data.values))
    throw new Error("Mash charts require inline data.");
  const values = data.values.map((value: unknown) => {
    if (!value || typeof value !== "object" || Array.isArray(value))
      throw new Error("Mash returned an invalid chart row.");
    return value;
  });
  const styles = getComputedStyle(host);
  const token = (name: string) => styles.getPropertyValue(name).trim();
  const colors = [
    "--chart-1",
    "--chart-2",
    "--chart-3",
    "--chart-4",
    "--chart-5",
    "--chart-6",
    "--chart-7",
    "--chart-8",
  ].map(token);
  const labelExpr = `${JSON.stringify(Object.fromEntries(Object.entries(agents).map(([id, agent]) => [id, agent.name])))}[datum.label] || datum.label`;
  // Vega-Lite compiles the grammar. The boundary above restricts its IO.
  const definition: TopLevelSpec = {
    ...spec,
    mark: { ...mark, type },
    data: { values },
    width: Math.max(100, width),
    height,
    autosize: { type: "fit", contains: "padding", resize: true },
    background: "transparent",
    config: {
      ...(typeof spec.config === "object" ? spec.config : {}),
      font: token("--type-sans"),
      view: { stroke: null },
      axis: {
        labelExpr,
        labelColor: token("--text-muted"),
        titleColor: token("--text-body"),
        gridColor: token("--line-divider"),
        domainColor: token("--line-strong"),
        tickColor: token("--line-strong"),
        labelFontSize: 11,
        titleFontSize: 12,
      },
      legend: showLegend
        ? {
            labelColor: token("--text-muted"),
            titleColor: token("--text-body"),
            orient: "bottom",
            columns: Math.max(1, Math.floor(width / 160)),
            columnPadding: 12,
            rowPadding: 8,
            labelLimit: 130,
          }
        : { disable: true },
      title: { color: token("--text-strong") },
      range: { category: colors, heatmap: [token("--surface-muted"), token("--chart-1")] },
    },
  };
  return definition;
}

/** Native Vega owns word placement and sizing for both SDK exports and the dashboard. */
function themedWordcloud(
  spec: VegaChartSpec,
  host: HTMLElement,
  width: number,
  height: number,
  accentIndex?: number,
): Spec {
  const data = spec.data;
  const marks = spec.marks;
  if (
    !Array.isArray(data) ||
    data.length !== 1 ||
    !data[0] ||
    !Array.isArray(data[0].values) ||
    data[0].values.length > 25 ||
    !Array.isArray(data[0].transform) ||
    data[0].transform.length !== 1 ||
    data[0].transform[0]?.type !== "wordcloud" ||
    !Array.isArray(marks) ||
    marks.length !== 1 ||
    marks[0]?.type !== "text"
  )
    throw new Error("Mash word clouds require bounded inline words and a text mark.");
  const styles = getComputedStyle(host);
  const token = (name: string) => styles.getPropertyValue(name).trim();
  const colors = Array.from({ length: 8 }, (_, index) => token(`--chart-${index + 1}`));
  const signals = Array.isArray(spec.signals) ? spec.signals : [];
  const config = spec.config && typeof spec.config === "object" ? spec.config : {};
  const definition = { ...spec };
  delete definition.title;
  // Vega validates the grammar on embedding. The local loader denies all external IO.
  return {
    ...definition,
    width: Math.max(100, width),
    height,
    padding: 0,
    background: "transparent",
    autosize: { type: "fit", contains: "padding", resize: true },
    signals: [
      ...signals.filter((signal) => signal.name !== "cloudFont" && signal.name !== "cloudColor"),
      { name: "cloudFont", value: token("--type-sans") },
      {
        name: "cloudColor",
        value:
          accentIndex === undefined
            ? null
            : colors[Math.abs(Math.trunc(accentIndex)) % colors.length],
      },
    ],
    config: { ...config, range: { category: colors } },
  };
}
