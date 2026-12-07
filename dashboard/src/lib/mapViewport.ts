/**
 * Where a zoomable map is looking. A point drawn at `p` (a share of the map's
 * width or height) appears at `p * scale + x` or `p * scale + y`.
 */
export interface MapViewport {
  readonly scale: number;
  readonly x: number;
  readonly y: number;
}

export interface MapPoint {
  readonly x: number;
  readonly y: number;
}

export const wholeMap: MapViewport = { scale: 1, x: 0, y: 0 };
export const maxMapScale = 32;

/** Keep the map covering its frame: never smaller than it, never dragged off it. */
export function clampViewport(view: MapViewport): MapViewport {
  const scale = Math.min(maxMapScale, Math.max(1, Number.isFinite(view.scale) ? view.scale : 1));
  const bound = (offset: number) =>
    Math.min(0, Math.max(1 - scale, Number.isFinite(offset) ? offset : 0));
  return { scale, x: bound(view.x), y: bound(view.y) };
}

/** Zoom by `factor`, keeping the map position under `anchor` where it is. */
export function zoomViewport(
  view: MapViewport,
  factor: number,
  anchor: MapPoint = { x: 0.5, y: 0.5 },
): MapViewport {
  const scale = Math.min(maxMapScale, Math.max(1, view.scale * factor));
  const ratio = scale / view.scale;
  return clampViewport({
    scale,
    x: anchor.x - (anchor.x - view.x) * ratio,
    y: anchor.y - (anchor.y - view.y) * ratio,
  });
}

export function panViewport(view: MapViewport, dx: number, dy: number): MapViewport {
  return clampViewport({ scale: view.scale, x: view.x + dx, y: view.y + dy });
}

/**
 * Follow two fingers: the map position that was under the first pair's middle
 * stays under the second pair's middle, scaled by how far they spread.
 */
export function pinchViewport(
  start: MapViewport,
  from: readonly [MapPoint, MapPoint],
  to: readonly [MapPoint, MapPoint],
  aspect: number,
): MapViewport {
  const span = ([a, b]: readonly [MapPoint, MapPoint]) =>
    Math.hypot((a.x - b.x) * aspect, a.y - b.y);
  const middle = ([a, b]: readonly [MapPoint, MapPoint]) => ({
    x: (a.x + b.x) / 2,
    y: (a.y + b.y) / 2,
  });
  const before = middle(from);
  const after = middle(to);
  const distance = span(from);
  const zoomed = zoomViewport(start, distance > 0 ? span(to) / distance : 1, before);
  return panViewport(zoomed, after.x - before.x, after.y - before.y);
}

/** Bring a circle of the unzoomed map (in shares of width and height) into the frame. */
export function fitViewport(
  centre: MapPoint,
  radius: MapPoint,
  fill = 0.42,
  limit = maxMapScale,
): MapViewport {
  const scale = Math.min(limit, fill / Math.max(radius.x, radius.y, fill / limit));
  return clampViewport({ scale, x: 0.5 - centre.x * scale, y: 0.5 - centre.y * scale });
}

export function sameViewport(a: MapViewport, b: MapViewport): boolean {
  return a.scale === b.scale && a.x === b.x && a.y === b.y;
}
