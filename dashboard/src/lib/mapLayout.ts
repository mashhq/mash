import type { MapChat } from "./clusterMap";
import { type Frame, type MapCamera, pointGrowth, toScreen } from "./mapCamera";

/** The colours the map cycles through, after which a group reuses one. */
export const mapColorCount = 8;
/** The colour index of a point in no group: the one after the cycle. */
export const neutralColor = 8;

/** Where each point and group name of a map is drawn, before any zoom. */
export interface MapLayout {
  /** The row identity of each point. */
  readonly rows: readonly number[];
  /** Positions in [-1, 1] across the frame, y up. */
  readonly u: Float32Array;
  readonly v: Float32Array;
  /** A colour index: a group's place in the map's colours, or `neutralColor`. */
  readonly color: Uint8Array;
  /** An index into `sizes`. */
  readonly size: Uint16Array;
  /** Point diameters in CSS px at the whole-map zoom. */
  readonly sizes: readonly number[];
  readonly labels: readonly MapLabel[];
}

export interface MapLabel {
  /** A group ID, or "ungrouped". */
  readonly group: string;
  readonly text: string;
  readonly u: number;
  readonly v: number;
  /** Null for the neutral colour. */
  readonly color: number | null;
  /** Larger groups keep their name when names would collide. */
  readonly weight: number;
}

export function colorIndex(chat: MapChat | undefined): number {
  return chat?.color == null ? neutralColor : chat.color % mapColorCount;
}

/** Sizes rounded to a quarter pixel, so the renderer reads a short list of them. */
export function sizeTable(diameters: readonly number[]): {
  readonly sizes: readonly number[];
  readonly index: Uint16Array;
} {
  const sizes: number[] = [];
  const known = new Map<number, number>();
  const index = new Uint16Array(diameters.length);
  for (const [at, diameter] of diameters.entries()) {
    const size = Math.max(1, Math.round(diameter * 4) / 4);
    let found = known.get(size);
    if (found === undefined) {
      found = sizes.length;
      known.set(size, found);
      sizes.push(size);
    }
    index[at] = found;
  }
  return { sizes, index };
}

/**
 * Fit the semantic map's coordinates into the frame, centred. Its two axes
 * may stretch to fill the frame, but no more than 1.5 times each other, so
 * a phone does not squeeze the map into a strip.
 */
export function semanticLayout(
  values: readonly Readonly<Record<string, unknown>>[],
  chats: ReadonlyMap<number, MapChat>,
  frame: Frame,
): MapLayout | null {
  const placed = values.flatMap((value, index) => {
    const { x, y } = value;
    if (typeof x !== "number" || typeof y !== "number" || !Number.isFinite(x + y)) return [];
    const row = typeof value.__mash_row === "number" ? value.__mash_row : index;
    return [{ row, x, y }];
  });
  if (!placed.length || !frame.width || !frame.height) return null;
  const xs = placed.map((point) => point.x);
  const ys = placed.map((point) => point.y);
  const low = { x: Math.min(...xs), y: Math.min(...ys) };
  const span = {
    x: Math.max(...xs) - low.x || 1,
    y: Math.max(...ys) - low.y || 1,
  };
  const margin = 0.88;
  let sx = (frame.width * margin) / span.x;
  let sy = (frame.height * margin) / span.y;
  sx = Math.min(sx, sy * 1.5);
  sy = Math.min(sy, sx * 1.5);
  const toU = (x: number) => ((x - low.x - span.x / 2) * sx * 2) / frame.width;
  const toV = (y: number) => ((y - low.y - span.y / 2) * sy * 2) / frame.height;
  // Smaller points for a fuller map; the zoom grows them.
  const diameter = 2 * Math.sqrt(Math.max(10, Math.min(86, 24_000 / placed.length)) / Math.PI);
  const u = new Float32Array(placed.length);
  const v = new Float32Array(placed.length);
  const color = new Uint8Array(placed.length);
  const diameters: number[] = [];
  const groups = new Map<string, { su: number; sv: number; count: number; chat: MapChat }>();
  for (const [index, point] of placed.entries()) {
    const chat = chats.get(point.row);
    u[index] = toU(point.x);
    v[index] = toV(point.y);
    color[index] = colorIndex(chat);
    diameters.push(chat?.color == null ? diameter * 0.65 : diameter);
    if (!chat || chat.color === null) continue;
    const group = groups.get(chat.group) ?? { su: 0, sv: 0, count: 0, chat };
    group.su += u[index] ?? 0;
    group.sv += v[index] ?? 0;
    group.count += 1;
    groups.set(chat.group, group);
  }
  const { sizes, index } = sizeTable(diameters);
  return {
    rows: placed.map((point) => point.row),
    u,
    v,
    color,
    size: index,
    sizes,
    // A group's name sits at the middle of its chats.
    labels: [...groups.entries()].map(([group, { su, sv, count, chat }]) => ({
      group,
      text: chat.label,
      u: su / count,
      v: sv / count,
      color: chat.color === null ? null : chat.color % mapColorCount,
      weight: count,
    })),
  };
}

/** The extent of a group's points, in map units. */
export function groupBox(
  layout: MapLayout,
  chats: ReadonlyMap<number, MapChat>,
  group: string,
): { left: number; right: number; bottom: number; top: number } | null {
  let box: { left: number; right: number; bottom: number; top: number } | null = null;
  for (const [index, row] of layout.rows.entries()) {
    if (chats.get(row)?.group !== group) continue;
    const u = layout.u[index] ?? 0;
    const v = layout.v[index] ?? 0;
    box = box
      ? {
          left: Math.min(box.left, u),
          right: Math.max(box.right, u),
          bottom: Math.min(box.bottom, v),
          top: Math.max(box.top, v),
        }
      : { left: u, right: u, bottom: v, top: v };
  }
  return box;
}

/** A point's drawn diameter, in px, at this zoom. */
export function drawnSize(layout: MapLayout, index: number, camera: MapCamera): number {
  return (layout.sizes[layout.size[index] ?? 0] ?? 4) * pointGrowth(camera);
}

export interface Box {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

export interface PlacedLabel {
  readonly label: MapLabel;
  readonly x: number;
  readonly y: number;
  readonly small: boolean;
}

function overlaps(a: Box, b: Box): boolean {
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

/**
 * The group names that fit: larger groups first, each at its place and
 * smaller when the full size would collide, and none that would overlap
 * another, the controls drawn over the map (`avoid`) or the frame's edge.
 */
export function placeLabels(
  labels: readonly MapLabel[],
  camera: MapCamera,
  frame: Frame,
  measure: (text: string) => number,
  avoid: readonly Box[] = [],
): readonly PlacedLabel[] {
  const taken: Box[] = [...avoid];
  const placed: PlacedLabel[] = [];
  const widest = Math.min(200, frame.width * 0.42);
  const pad = 3;
  for (const label of [...labels].sort((a, b) => b.weight - a.weight)) {
    const at = toScreen(camera, frame, label.u, label.v);
    if (at.x < 0 || at.y < 0 || at.x > frame.width || at.y > frame.height) continue;
    for (const small of [false, true]) {
      const width = Math.min(widest, measure(label.text)) * (small ? 11 / 13 : 1);
      const height = small ? 15 : 18;
      const box = {
        left: at.x - width / 2 - pad,
        right: at.x + width / 2 + pad,
        top: at.y - height / 2,
        bottom: at.y + height / 2,
      };
      const clipped =
        box.left < 2 || box.top < 2 || box.right > frame.width - 2 || box.bottom > frame.height - 2;
      if (clipped || taken.some((other) => overlaps(box, other))) continue;
      taken.push(box);
      placed.push({ label, x: at.x, y: at.y, small });
      break;
    }
  }
  return placed;
}
