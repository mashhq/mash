import type { Scalar } from "./insights";
import type { MapViewport } from "./mapViewport";
import { chatHref } from "./route.svelte";
import type { ThemeChart, ThemeMember, ThemeResult } from "./themeTypes";
import type { VegaChartSpec } from "./vegaChart";

/** The membership layout's own bound; larger results keep the server's sample. */
export const clusterMapLimit = 10_000;

const mapColumns = [
  "x",
  "y",
  "cluster_id",
  "label",
  "source_id",
  "chat_id",
  "turn_id",
  "title",
] as const;

function clusterMembers(result: ThemeResult): readonly ThemeMember[] {
  return [
    ...result.summaries.flatMap((group) => result.memberships[group.id] ?? []),
    ...(result.memberships.ungrouped ?? []),
  ];
}

/**
 * Plot every analysed chat or turn. The server's map charts hold a repeatable
 * sample of 2,000 points, while the same result's membership places all of
 * them, with the same coordinates, groups and source identities.
 */
export function completeClusterCharts(result: ThemeResult): ThemeResult {
  if (result.kind !== "clusters") return result;
  const members = clusterMembers(result);
  if (
    members.length > clusterMapLimit ||
    members.some((member) => !Number.isFinite(member.x) || !Number.isFinite(member.y))
  )
    return result;
  const labels = new Map(result.summaries.map((group) => [group.id, group.label]));
  const cells: Record<(typeof mapColumns)[number], (member: ThemeMember) => Scalar> = {
    x: (member) => member.x,
    y: (member) => member.y,
    cluster_id: (member) => member.cluster_id,
    label: (member) => labels.get(member.cluster_id ?? "") ?? "Ungrouped",
    source_id: (member) => member.ref.source_id,
    chat_id: (member) => member.ref.chat_id,
    turn_id: (member) => member.ref.turn_id ?? null,
    title: (member) => member.title,
  };
  const charts = Object.fromEntries(
    Object.entries(result.charts).map(([key, chart]) => {
      const names = chart.columns.map((column) => column.name);
      if (
        (key !== "map" && key !== "groups") ||
        chart.rows.length >= members.length ||
        names.length !== mapColumns.length ||
        !mapColumns.every((name) => names.includes(name))
      )
        return [key, chart];
      const complete: ThemeChart = {
        ...chart,
        rows: members.map((member) =>
          names.map((name) => cells[name as (typeof mapColumns)[number]](member)),
        ),
        // Both layouts are drawn from the rows; the sampled copies would go stale.
        vega_lite: chart.vega_lite ? { ...chart.vega_lite, data: { values: [] } } : null,
        ...(chart.vega === undefined ? {} : { vega: null }),
      };
      return [key, complete];
    }),
  );
  return { ...result, charts };
}

/** How much of the result a still-sampled map shows, or null when it shows all of it. */
export function clusterMapSample(
  result: ThemeResult,
  chart: ThemeChart,
): { readonly shown: number; readonly total: number } | null {
  if (result.kind !== "clusters") return null;
  const total =
    result.summaries.reduce((sum, group) => sum + (result.memberships[group.id]?.length ?? 0), 0) +
    (result.ungrouped_count ? (result.memberships.ungrouped?.length ?? 0) : 0);
  return chart.rows.length < total ? { shown: chart.rows.length, total } : null;
}

/** One plotted point, with what is needed to describe and open it. */
export interface MapChat {
  readonly row: number;
  readonly title: string;
  /** A group ID, or "ungrouped". */
  readonly group: string;
  readonly label: string;
  /** The group's position in the map's colours, or null when ungrouped. */
  readonly color: number | null;
  readonly href: string;
  readonly project: string | null;
  readonly updated: number | null;
  readonly turn: string | null;
}

function memberKey(source: unknown, chat: unknown, turn: unknown): string {
  return JSON.stringify([source, chat, turn ?? null]);
}

/** The plotted rows of a presented map chart (`chartRows`), by their row identity. */
export function mapChats(
  original: ThemeResult,
  rows: readonly Readonly<Record<string, unknown>>[],
): ReadonlyMap<number, MapChat> {
  const chats = new Map<number, MapChat>();
  if (original.kind !== "clusters") return chats;
  const members = new Map(
    clusterMembers(original).map((member) => [
      memberKey(member.ref.source_id, member.ref.chat_id, member.ref.turn_id),
      member,
    ]),
  );
  const nodes = new Map(original.provenance.sources.map((source) => [source.id, source.node]));
  const colors = new Map(original.summaries.map((group, index) => [group.id, index]));
  for (const [index, value] of rows.entries()) {
    const row = typeof value.__mash_row === "number" ? value.__mash_row : index;
    if (typeof value.source_id !== "string" || typeof value.chat_id !== "string") continue;
    const member = members.get(memberKey(value.source_id, value.chat_id, value.turn_id));
    const group = typeof value.cluster_id === "string" ? value.cluster_id : "ungrouped";
    chats.set(row, {
      row,
      title: typeof value.title === "string" && value.title ? value.title : "Untitled chat",
      group: colors.has(group) ? group : "ungrouped",
      label: typeof value.label === "string" && colors.has(group) ? value.label : "Ungrouped",
      color: colors.get(group) ?? null,
      href: chatHref(
        value.chat_id,
        nodes.get(value.source_id) ?? "",
        member?.first_message_id ?? "",
      ),
      project: member?.project ?? null,
      updated: member?.timestamps.length ? Math.max(...member.timestamps) : null,
      turn: typeof value.turn_id === "string" ? value.turn_id : null,
    });
  }
  return chats;
}

/** The values a zoomable map reads; both layouts define these four. */
export function viewSignals(
  view: MapViewport,
  selected: number | null,
): Readonly<Record<string, number>> {
  return { viewScale: view.scale, viewX: view.x, viewY: view.y, selectedRow: selected ?? -1 };
}

function field(channel: unknown): string | null {
  return channel &&
    typeof channel === "object" &&
    "field" in channel &&
    typeof channel.field === "string" &&
    "type" in channel &&
    channel.type === "quantitative"
    ? channel.field
    : null;
}

function extent(
  values: readonly unknown[],
  name: string,
): readonly [low: number, span: number] | null {
  let low = Number.POSITIVE_INFINITY;
  let high = Number.NEGATIVE_INFINITY;
  for (const value of values) {
    const cell =
      value && typeof value === "object" ? (value as Record<string, unknown>)[name] : null;
    if (typeof cell !== "number" || !Number.isFinite(cell)) return null;
    low = Math.min(low, cell);
    high = Math.max(high, cell);
  }
  if (low > high) return null;
  const margin = (high - low || 2) * 0.06;
  return [low - margin, (high - low || 2) + margin * 2];
}

/**
 * Give the semantic map (Vega-Lite) the same view as the membership layout:
 * its two position scales read their domains from the view parameters, so a
 * zoom or a pan moves the points and leaves their size alone. Null when the
 * chart is not one plain scatter of numbers.
 */
export function zoomableMapSpec(spec: VegaChartSpec | null | undefined): VegaChartSpec | null {
  if (!spec || spec.facet || spec.layer || Array.isArray(spec.data)) return null;
  const data = spec.data;
  const encoding = spec.encoding;
  if (!data || typeof data !== "object" || !("values" in data) || !Array.isArray(data.values))
    return null;
  if (!encoding || typeof encoding !== "object" || !("x" in encoding) || !("y" in encoding))
    return null;
  const xField = field(encoding.x);
  const yField = field(encoding.y);
  const x = xField ? extent(data.values, xField) : null;
  const y = yField ? extent(data.values, yField) : null;
  if (!x || !y) return null;
  const mark = typeof spec.mark === "object" && spec.mark !== null ? spec.mark : {};
  const color = "color" in encoding && typeof encoding.color === "object" ? encoding.color : null;
  // Smaller points for a fuller map, growing as the reader zooms in.
  const area = Math.max(10, Math.min(86, 24_000 / data.values.length));
  const size = (limit: number, share: number) => ({
    expr: `min(${limit}, ${area * share} * pow(viewScale, 0.8))`,
  });
  const domain = (low: string, high: string) => ({
    domain: [{ expr: low }, { expr: high }],
    zero: false,
    nice: false,
  });
  return {
    ...spec,
    padding: 0,
    params: [
      { name: "viewScale", value: 1 },
      { name: "viewX", value: 0 },
      { name: "viewY", value: 0 },
      { name: "selectedRow", value: -1 },
    ],
    // Hover and selection are drawn by the dashboard, as text.
    mark: { ...mark, clip: true, tooltip: false },
    encoding: {
      ...encoding,
      // The groups listed under the map are its key.
      ...(color ? { color: { ...color, legend: null } } : {}),
      size: {
        condition: [
          // Large enough that the selected point's colour shows inside its ring.
          { test: "datum.__mash_row === selectedRow", value: size(220, 4) },
          { test: "datum.cluster_id === 'ungrouped'", value: size(30, 0.4) },
        ],
        value: size(86, 1),
      },
      x: {
        ...(encoding.x as object),
        scale: domain(
          `${x[0]} - viewX / viewScale * ${x[1]}`,
          `${x[0]} + (1 - viewX) / viewScale * ${x[1]}`,
        ),
      },
      y: {
        ...(encoding.y as object),
        scale: domain(
          `${y[0]} + (1 - (1 - viewY) / viewScale) * ${y[1]}`,
          `${y[0]} + (1 + viewY / viewScale) * ${y[1]}`,
        ),
      },
    },
  };
}
