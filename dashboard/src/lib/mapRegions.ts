import { hierarchy, pack } from "d3-hierarchy";
import type { MapChat } from "./clusterMap";
import type { Frame } from "./mapCamera";
import { colorIndex, type MapLabel, type MapLayout, mapColorCount, sizeTable } from "./mapLayout";

/** The membership layout's bounds, as the service bounds its group charts. */
const pointLimit = 10_000;
const groupLimit = 51;

interface Member {
  readonly row: number;
  readonly x: number;
  readonly y: number;
}
interface Group {
  readonly id: string;
  readonly label: string;
  readonly members: Member[];
}
interface Point extends Member {
  readonly r: number;
}

/**
 * Place the membership layout ("groups"): each group a packed circular
 * region sized by its chats across the top of the frame, its chats inside it
 * keeping their direction from the group's semantic centre and their order
 * of distance from it, the ungrouped ones in a grid along the bottom, and
 * every group's name low in its region.
 */
export function regionLayout(
  values: readonly Readonly<Record<string, unknown>>[],
  chats: ReadonlyMap<number, MapChat>,
  frame: Frame,
): MapLayout {
  const { width, height } = frame;
  if (values.length > pointLimit)
    throw new Error(`Mash group layouts support at most ${pointLimit} points.`);
  const groups = new Map<string, Group>();
  const ungrouped: Member[] = [];
  for (const [index, value] of values.entries()) {
    const row = typeof value.__mash_row === "number" ? value.__mash_row : index;
    const { x, y } = value;
    if (typeof x !== "number" || typeof y !== "number" || !Number.isFinite(x + y)) continue;
    const group = value.cluster_id;
    if (group == null) {
      ungrouped.push({ row, x, y });
      continue;
    }
    const id = String(group);
    const entry = groups.get(id) ?? { id, label: String(value.label ?? group), members: [] };
    entry.members.push({ row, x, y });
    groups.set(id, entry);
  }
  if (groups.size + Number(ungrouped.length > 0) > groupLimit)
    throw new Error(`Mash group layouts support at most ${groupLimit} groups.`);

  const regionHeight = height * 0.78;
  const neutralHeight = height * 0.14;
  const neutralTop = height * 0.84;
  const stretch = Math.min(1.7, Math.max(1, width / regionHeight));
  const placed: Point[] = [];
  const labels: MapLabel[] = [];
  const groupColors = new Map([...chats.values()].map((chat) => [chat.group, chat.color]));
  // Only the groups are packed, each sized by its members, in a fixed order.
  type Node = { readonly size: number; readonly group?: Group };
  const ordered = [...groups.values()].sort((a, b) =>
    order(a.id) < order(b.id) ? -1 : order(a.id) > order(b.id) ? 1 : 0,
  );
  const root = pack<Node>().size([width, regionHeight]).padding(18)(
    hierarchy<Node>({ size: 0 }, (node) =>
      node.group ? undefined : ordered.map((group) => ({ size: group.members.length, group })),
    ).sum((node) => node.size),
  );
  for (const node of root.children ?? []) {
    const group = node.data.group;
    if (!group) continue;
    const r = node.r;
    const centre = { x: width / 2 + (node.x - width / 2) * stretch, y: node.y };
    const count = group.members.length;
    const mean = {
      x: group.members.reduce((sum, member) => sum + member.x, 0) / count,
      y: group.members.reduce((sum, member) => sum + member.y, 0) / count,
    };
    const ranked = group.members
      .map((member) => ({ member, distance: Math.hypot(member.x - mean.x, member.y - mean.y) }))
      .sort((a, b) => a.distance - b.distance || a.member.row - b.member.row);
    const radius = Math.max(1.5, Math.min(7, r * 0.08, (r * 0.3) / Math.sqrt(count)));
    for (const [at, { member, distance }] of ranked.entries()) {
      const rank = at + 1;
      const reach = Math.sqrt((rank - 1) / count) * r * 0.5;
      const dx = distance > 0 ? (member.x - mean.x) / distance : Math.cos(rank * 2.39996);
      const dy = distance > 0 ? (member.y - mean.y) / distance : Math.sin(rank * 2.39996);
      placed.push({
        row: member.row,
        x: centre.x + dx * reach,
        y: centre.y - r * 0.2 + dy * reach,
        r: radius,
      });
    }
    const known = groupColors.get(group.id);
    labels.push({
      group: group.id,
      text: group.label,
      u: (2 * centre.x) / width - 1,
      // Low in the region, under its chats.
      v: 1 - (2 * (node.y + r * 0.5)) / height,
      color: known == null ? null : known % mapColorCount,
      weight: count,
    });
  }

  const count = ungrouped.length;
  if (count) {
    const cell = Math.min(
      14,
      Math.max(6, 110 / Math.sqrt(count)),
      Math.sqrt((width * neutralHeight) / count),
    );
    const columns = Math.max(1, Math.floor(width / cell));
    const lines = Math.ceil(count / columns);
    const radius = Math.max(1.2, Math.min(5, cell * 0.35));
    const strip = [...ungrouped].sort((a, b) => a.row - b.row);
    for (const [at, member] of strip.entries()) {
      placed.push({
        ...member,
        x: width / 2 + ((at % columns) - (Math.min(count, columns) - 1) / 2) * cell,
        y: neutralTop + neutralHeight / 2 + (Math.floor(at / columns) - (lines - 1) / 2) * cell,
        r: radius,
      });
    }
    labels.push({
      group: "ungrouped",
      text: "Ungrouped",
      u: 0,
      v: 1 - (2 * (neutralTop - 12)) / height,
      color: null,
      weight: 0,
    });
  }

  const shown = placed.filter((point) => Number.isFinite(point.x + point.y + point.r));
  const u = new Float32Array(shown.length);
  const v = new Float32Array(shown.length);
  const color = new Uint8Array(shown.length);
  for (const [index, point] of shown.entries()) {
    u[index] = (2 * point.x) / width - 1;
    v[index] = 1 - (2 * point.y) / height;
    color[index] = colorIndex(chats.get(point.row));
  }
  const { sizes, index } = sizeTable(shown.map((point) => point.r * 2));
  return {
    rows: shown.map((point) => point.row),
    u,
    v,
    color,
    size: index,
    sizes,
    labels: labels.filter((label) => Number.isFinite(label.u + label.v)),
  };
}

/** Groups are packed in the order of their identity's JSON, as saved layouts always were. */
function order(id: string): string {
  return JSON.stringify(id);
}
