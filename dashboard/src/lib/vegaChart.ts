import type { Spec } from "vega";
import type { TopLevelSpec } from "vega-lite";
import { agents } from "./agents";
import { isClusterRegions, themedClusterRegions } from "./clusterRegions";
import type { ChartKind, ChartPoint } from "./insightChart";
import { wordcloudSpec } from "./wordcloud";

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
  if (kind === "wordcloud" || kind === "pie" || kind === "donut" || kind === "histogram")
    return null;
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
    return isClusterRegions(spec)
      ? themedClusterRegions(spec, host, width, height)
      : themedWordcloud(spec, host, width, height, accentIndex);
  const facet = spec.facet;
  const unit = facet ? spec.spec : spec;
  if (!unit || typeof unit !== "object" || Array.isArray(unit))
    throw new Error("Mash facets require one inline chart.");
  const plot = unit as VegaChartSpec;
  if (
    facet &&
    (typeof facet !== "object" ||
      !("field" in facet) ||
      typeof facet.field !== "string" ||
      plot.data ||
      plot.facet ||
      plot.layer)
  )
    throw new Error("Mash facets require one field and one shared inline dataset.");
  const mark =
    typeof plot.mark === "object" && plot.mark !== null ? plot.mark : { type: plot.mark };
  const type = "type" in mark ? mark.type : undefined;
  if (
    type !== "bar" &&
    type !== "line" &&
    type !== "area" &&
    type !== "point" &&
    type !== "rect" &&
    type !== "circle" &&
    type !== "arc"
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
  if (values.length > 100000) throw new Error("This chart has too many rows.");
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
    mark: {
      ...mark,
      type,
      ...(type === "arc"
        ? {
            stroke: token("--surface-page"),
            ...("innerRadius" in mark && mark.innerRadius !== 0
              ? { innerRadius: { expr: "min(width, height) * 0.3" } }
              : {}),
          }
        : {}),
    },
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
      header: {
        labelColor: token("--text-strong"),
        labelFontSize: 13,
        labelFontWeight: 500,
        labelPadding: 16,
        labelLimit: Math.max(100, width / (width < 560 ? 1 : 2) - 48),
        title: null,
      },
      range: { category: colors, heatmap: [token("--surface-muted"), token("--chart-1")] },
    },
  };
  const encoding = plot.encoding && typeof plot.encoding === "object" ? plot.encoding : {};
  const color =
    "color" in encoding && encoding.color && typeof encoding.color === "object"
      ? encoding.color
      : {};
  const colorScale =
    "scale" in color && color.scale && typeof color.scale === "object" ? color.scale : {};
  const colorDomain =
    "domain" in colorScale && Array.isArray(colorScale.domain) ? colorScale.domain : null;
  const pointEncoding = {
    ...encoding,
    ...((type === "point" || type === "circle") && values.some((row) => "cluster_id" in row)
      ? {
          color: {
            ...color,
            ...(colorDomain
              ? {
                  scale: {
                    ...colorScale,
                    range: colorDomain.map((id, index) =>
                      id === "ungrouped" ? token("--text-faint") : colors[index % colors.length],
                    ),
                  },
                }
              : {}),
            condition: { test: "datum.cluster_id === 'ungrouped'", value: token("--text-faint") },
          },
          // A zoomable map (clusterMap.ts) names the row the reader selected.
          ...(Array.isArray(spec.params) &&
          spec.params.some((param) => param?.name === "selectedRow")
            ? {
                stroke: {
                  condition: {
                    test: "datum.__mash_row === selectedRow",
                    value: token("--text-strong"),
                  },
                  value: null,
                },
                strokeWidth: { value: 2.5 },
              }
            : {}),
        }
      : {}),
  };
  if (facet && typeof facet === "object" && "field" in facet && typeof facet.field === "string") {
    if (new Set(values.map((row) => row[facet.field as keyof typeof row])).size > 51)
      throw new Error("This chart has too many groups.");
    const columns = width < 560 ? 1 : 2;
    const root = { ...spec };
    delete root.width;
    delete root.height;
    return {
      ...root,
      data: { values },
      facet: { ...facet, field: facet.field, type: "nominal" },
      columns,
      spacing: 24,
      autosize: { type: "pad", contains: "padding" },
      background: "transparent",
      config: { ...definition.config, view: { stroke: token("--line-divider"), strokeWidth: 1 } },
      spec: {
        ...plot,
        mark: { ...mark, type },
        encoding: pointEncoding,
        width: Math.max(100, (width - 32 - 40 * (columns - 1)) / columns),
        height: columns === 1 ? 120 : 140,
      },
    };
  }
  definition.encoding = pointEncoding;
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
  const rebuilt = wordcloudSpec(spec);
  const definition = { ...rebuilt };
  delete definition.title;
  const styles = getComputedStyle(host);
  const token = (name: string) => styles.getPropertyValue(name).trim();
  const colors = Array.from({ length: 8 }, (_, index) => token(`--chart-${index + 1}`));
  const signals = Array.isArray(rebuilt.signals) ? rebuilt.signals : [];
  const config = spec.config && typeof spec.config === "object" ? spec.config : {};
  // Vega validates the grammar on embedding. The local loader denies all external IO.
  return {
    ...definition,
    width: Math.max(100, width),
    height,
    padding: 0,
    background: "transparent",
    autosize: { type: "none", contains: "padding" },
    signals: [
      ...signals.filter(
        (signal) => !["cloudFont", "cloudColor", "cloudHeight"].includes(signal.name),
      ),
      { name: "cloudHeight", value: height },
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
