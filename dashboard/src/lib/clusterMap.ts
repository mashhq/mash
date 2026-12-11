import type { Scalar } from "./insights";
import { chatHref } from "./route.svelte";
import type { ThemeChart, ThemeMember, ThemeResult } from "./themeTypes";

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
