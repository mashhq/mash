import type { Spec } from "vega";
import template from "../../../insights/src/mash/insights/cluster_regions.json";
import type { Scalar } from "./insights";
import type { VegaChartSpec } from "./vegaChart";

export function isClusterRegions(spec: VegaChartSpec): boolean {
  return record(spec.usermeta)?.["mash.layout"] === "cluster-regions-v1";
}

/** Execute the shared, bounded layout with data supplied by the saved result. */
export function clusterRegionSpec(
  values: readonly Record<string, unknown>[],
  colorDomain: readonly Scalar[],
  colorField = "cluster_id",
  xField = "x",
  yField = "y",
): VegaChartSpec {
  if (values.length > 10_000 || colorDomain.length > 100)
    throw new Error("Mash group layouts support at most 10000 points and 100 color categories.");
  const identities = new Set<number>();
  const rows = values.map((value) => {
    const row = value.__mash_row;
    if (typeof row !== "number" || !Number.isSafeInteger(row) || row < 0 || identities.has(row))
      throw new Error("Mash group layouts require unique source row identities.");
    identities.add(row);
    const group = value[colorField];
    if (!scalar(group) || Object.values(value).some((entry) => !scalar(entry)))
      throw new Error("Mash group layouts require scalar inline rows.");
    if (
      ![value[xField], value[yField]].every(
        (coordinate) => typeof coordinate === "number" && Number.isFinite(coordinate),
      )
    )
      throw new Error("Mash group layouts require finite numeric map coordinates.");
    return { ...value, [colorField]: group, __mash_row: row };
  });
  const members: Record<string, unknown>[] = [];
  const ungrouped: Record<string, unknown>[] = [];
  const groups = new Map<string, Record<string, unknown>>();
  for (const row of rows) {
    const group = row[colorField];
    const key = `group:${JSON.stringify(group)}`;
    const label = group === null ? "Ungrouped" : String(row.label ?? group);
    const leaf = {
      ...row,
      __mash_key: `row:${String(row.__mash_row).padStart(5, "0")}`,
      __mash_parent: group === null ? "root" : key,
      __mash_group: group,
      __mash_label: label,
      __mash_semantic_x: row[xField],
      __mash_semantic_y: row[yField],
    };
    if (group === null) ungrouped.push(leaf);
    else {
      groups.set(key, {
        __mash_key: key,
        __mash_parent: "root",
        __mash_group: group,
        __mash_label: label,
        __mash_size: Number(groups.get(key)?.__mash_size ?? 0) + 1,
      });
      members.push(leaf);
    }
  }
  if (groups.size + Number(ungrouped.length > 0) > 51)
    throw new Error("Mash group layouts support at most 51 groups.");
  // Only the groups are packed, each sized by its members.
  const hierarchy = [
    { __mash_key: "root", __mash_parent: null },
    ...[...groups.keys()].sort().map((key) => groups.get(key) ?? {}),
  ];
  const inputs = { rows, hierarchy, members, ungrouped };
  return {
    ...template,
    usermeta: {
      ...template.usermeta,
      "mash.color": colorField,
      "mash.x": xField,
      "mash.y": yField,
    },
    data: template.data.map((data) =>
      data.name in inputs ? { ...data, values: inputs[data.name as keyof typeof inputs] } : data,
    ),
    scales: template.scales.map((scale) => ({
      ...scale,
      domain: colorDomain.filter((value) => value !== null),
    })),
  };
}

export function themedClusterRegions(
  spec: VegaChartSpec,
  host: HTMLElement,
  width: number,
  height: number,
): Spec {
  const data = Array.isArray(spec.data) ? spec.data : [];
  const values = record(data.find((entry) => record(entry)?.name === "rows"))?.values;
  const scales = Array.isArray(spec.scales) ? spec.scales : [];
  const domain = record(scales.find((entry) => record(entry)?.name === "groups"))?.domain;
  const colorField = record(spec.usermeta)?.["mash.color"] ?? "cluster_id";
  const xField = record(spec.usermeta)?.["mash.x"] ?? "x";
  const yField = record(spec.usermeta)?.["mash.y"] ?? "y";
  if (
    !Array.isArray(values) ||
    !values.every((value) => record(value)) ||
    !Array.isArray(domain) ||
    !domain.every(scalar) ||
    typeof colorField !== "string" ||
    typeof xField !== "string" ||
    typeof yField !== "string"
  )
    throw new Error("Mash group layouts require bounded inline rows and a color domain.");
  const rebuilt = clusterRegionSpec(values, domain, colorField, xField, yField);
  const styles = getComputedStyle(host);
  const token = (name: string) => styles.getPropertyValue(name).trim();
  const signals: Record<string, unknown> = {
    regionFont: token("--type-sans"),
    regionText: token("--text-strong"),
    regionMuted: token("--text-faint"),
    regionStroke: token("--surface-raised"),
    regionColors: Array.from({ length: 8 }, (_, index) => token(`--chart-${index + 1}`)),
  };
  return {
    ...rebuilt,
    width: Math.max(100, width),
    height: Math.max(height, Math.min(540, width)),
    padding: 0,
    background: "transparent",
    // The frame is fixed: a zoomed map reaches past it, and fitting the frame
    // to its marks would resize the layout under the reader.
    autosize: { type: "none" },
    signals: template.signals.map((signal) =>
      signal.name in signals ? { name: signal.name, value: signals[signal.name] } : signal,
    ),
  } as Spec;
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}
function scalar(value: unknown): value is Scalar {
  return (
    value === null ||
    typeof value === "string" ||
    typeof value === "boolean" ||
    (typeof value === "number" && Number.isFinite(value))
  );
}
