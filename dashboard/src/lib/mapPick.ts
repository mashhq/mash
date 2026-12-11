import { type Frame, type MapCamera, pointGrowth } from "./mapCamera";
import type { MapLayout } from "./mapLayout";

/**
 * A layout's points sorted into a grid over the map ([-1, 1] on both axes),
 * so finding the point under a pointer reads the few cells around it rather
 * than every point, and never waits for the GPU (a WebGL pick reads pixels
 * back, which stalls each pointer move for as long as a frame takes to draw).
 */
export interface PointGrid {
  /** Cells along each side. */
  readonly side: number;
  /** Where each cell's points start in `points`; one more entry than cells. */
  readonly start: Uint32Array;
  /** Point indexes, cell by cell, in drawing order within a cell. */
  readonly points: Uint32Array;
  /** The largest point diameter at the whole-map zoom, in px. */
  readonly widest: number;
}

function cellAlong(value: number, side: number): number {
  return Math.min(side - 1, Math.max(0, Math.floor(((value + 1) / 2) * side)));
}

export function pointGrid(layout: MapLayout): PointGrid {
  const count = layout.rows.length;
  // About one point a cell.
  const side = Math.max(1, Math.min(256, Math.ceil(Math.sqrt(count))));
  const cell = new Uint32Array(count);
  const start = new Uint32Array(side * side + 1);
  for (let index = 0; index < count; index += 1) {
    const at = cellAlong(layout.v[index] ?? 0, side) * side + cellAlong(layout.u[index] ?? 0, side);
    cell[index] = at;
    start[at + 1] = (start[at + 1] ?? 0) + 1;
  }
  for (let at = 0; at < side * side; at += 1)
    start[at + 1] = (start[at + 1] ?? 0) + (start[at] ?? 0);
  const filled = start.slice(0, side * side);
  const points = new Uint32Array(count);
  for (let index = 0; index < count; index += 1) {
    const at = cell[index] ?? 0;
    const next = filled[at] ?? 0;
    points[next] = index;
    filled[at] = next + 1;
  }
  return { side, start, points, widest: Math.max(0, ...layout.sizes) };
}

/**
 * The point drawn nearest a place on the frame (px from its top left),
 * within `reach` px of its edge; the one drawn on top when the place is
 * inside several, as a pick of the drawn picture finds it.
 */
export function pointNear(
  grid: PointGrid,
  layout: MapLayout,
  camera: MapCamera,
  frame: Frame,
  x: number,
  y: number,
  reach: number,
): number | null {
  if (!frame.width || !frame.height) return null;
  const growth = pointGrowth(camera);
  const far = reach + (grid.widest * growth) / 2;
  // The map units of a place on the frame, as `toScreen` inverts.
  const toU = (px: number) => ((2 * px) / frame.width - 1 - camera.x) / camera.scale;
  const toV = (py: number) => (1 - (2 * py) / frame.height - camera.y) / camera.scale;
  const { side } = grid;
  const left = cellAlong(toU(x - far), side);
  const right = cellAlong(toU(x + far), side);
  const bottom = cellAlong(toV(y + far), side);
  const top = cellAlong(toV(y - far), side);
  let best: number | null = null;
  let bestGap = Number.POSITIVE_INFINITY;
  for (let row = bottom; row <= top; row += 1) {
    for (let column = left; column <= right; column += 1) {
      const at = row * side + column;
      for (let slot = grid.start[at] ?? 0; slot < (grid.start[at + 1] ?? 0); slot += 1) {
        const index = grid.points[slot] ?? 0;
        const px = ((camera.scale * (layout.u[index] ?? 0) + camera.x + 1) / 2) * frame.width;
        const py = ((1 - (camera.scale * (layout.v[index] ?? 0) + camera.y)) / 2) * frame.height;
        const radius = ((layout.sizes[layout.size[index] ?? 0] ?? 4) * growth) / 2;
        const gap = Math.max(0, Math.hypot(px - x, py - y) - radius);
        // Later points are drawn over earlier ones.
        if (gap > reach || gap > bestGap || (gap === bestGap && best !== null && index < best))
          continue;
        best = index;
        bestGap = gap;
      }
    }
  }
  return best;
}
