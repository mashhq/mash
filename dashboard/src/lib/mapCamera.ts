/**
 * Where the map is looking. Points are placed
 * in [-1, 1] on both axes across the whole frame (y up), and a point at
 * (u, v) appears at `scale * u + x` and `scale * v + y` in the same units.
 * deck.gl draws from the view state this gives (`flatViewState` in
 * `mapRender`); the selection drawn over it projects with `toScreen`.
 */
export interface MapCamera {
  readonly scale: number;
  readonly x: number;
  readonly y: number;
}

export const wholeMap: MapCamera = { scale: 1, x: 0, y: 0 };
export const maxMapScale = 40;

/** Keep the map covering its frame: never smaller than it, never dragged off it. */
export function clampCamera(camera: MapCamera): MapCamera {
  const scale = Math.min(
    maxMapScale,
    Math.max(1, Number.isFinite(camera.scale) ? camera.scale : 1),
  );
  const bound = (offset: number) =>
    Math.min(scale - 1, Math.max(1 - scale, Number.isFinite(offset) ? offset : 0));
  return { scale, x: bound(camera.x), y: bound(camera.y) };
}

/** A place on the frame, or a move across it, in [-1, 1] across the frame with y up. */
export interface FramePlace {
  readonly x: number;
  readonly y: number;
}

/** Zoom by `factor`, keeping the map position under `anchor` where it is. */
export function zoomCamera(
  camera: MapCamera,
  factor: number,
  anchor: FramePlace = { x: 0, y: 0 },
): MapCamera {
  const scale = Math.min(maxMapScale, Math.max(1, camera.scale * factor));
  const ratio = scale / camera.scale;
  return clampCamera({
    scale,
    x: anchor.x - (anchor.x - camera.x) * ratio,
    y: anchor.y - (anchor.y - camera.y) * ratio,
  });
}

/** Move by a distance across the frame (`frameMove`). */
export function panCamera(camera: MapCamera, move: FramePlace): MapCamera {
  return clampCamera({ scale: camera.scale, x: camera.x + move.x, y: camera.y + move.y });
}

/** Bring a box of the unzoomed map (map units) into the frame, filling `fill` of it. */
export function fitCamera(
  box: {
    readonly left: number;
    readonly right: number;
    readonly bottom: number;
    readonly top: number;
  },
  fill = 0.8,
): MapCamera {
  // A lone chat is shown among its neighbours, not magnified without bound.
  const span = Math.max(box.right - box.left, box.top - box.bottom, 0.1);
  const scale = Math.min(maxMapScale, Math.max(1, (2 * fill) / span));
  return clampCamera({
    scale,
    x: -scale * ((box.left + box.right) / 2),
    y: -scale * ((box.bottom + box.top) / 2),
  });
}

export function sameCamera(a: MapCamera, b: MapCamera): boolean {
  return (
    Math.abs(a.scale - b.scale) < 1e-6 && Math.abs(a.x - b.x) < 1e-6 && Math.abs(a.y - b.y) < 1e-6
  );
}

/** The step between two cameras, `t` of the way: zoom changes at an even pace. */
export function blendCamera(from: MapCamera, to: MapCamera, t: number): MapCamera {
  const scale = from.scale * (to.scale / from.scale) ** t;
  // The map position at the middle of the frame moves in a straight line.
  const centre = (offset: number, of: number) => -offset / of;
  const u = centre(from.x, from.scale) + (centre(to.x, to.scale) - centre(from.x, from.scale)) * t;
  const v = centre(from.y, from.scale) + (centre(to.y, to.scale) - centre(from.y, from.scale)) * t;
  return { scale, x: -u * scale, y: -v * scale };
}

export interface Frame {
  readonly width: number;
  readonly height: number;
}

/** Where a map position appears, in px from the frame's top left. */
export function toScreen(
  camera: MapCamera,
  frame: Frame,
  u: number,
  v: number,
): { readonly x: number; readonly y: number } {
  return {
    x: ((camera.scale * u + camera.x + 1) / 2) * frame.width,
    y: ((1 - (camera.scale * v + camera.y)) / 2) * frame.height,
  };
}

/** A place on the frame, from px to the units `zoomCamera` and `panCamera` take. */
export function framePlace(frame: Frame, x: number, y: number): FramePlace {
  return { x: (2 * x) / frame.width - 1, y: 1 - (2 * y) / frame.height };
}

/** A move of the pointer, from px to the map's units. */
export function frameMove(frame: Frame, dx: number, dy: number): FramePlace {
  return { x: (2 * dx) / frame.width, y: (-2 * dy) / frame.height };
}

/**
 * How much larger points are drawn at this zoom: they grow
 * slowly (as asinh), so a crowd separates as it zooms.
 */
export function pointGrowth(camera: MapCamera): number {
  return camera.scale > 1 ? Math.asinh(camera.scale) / Math.asinh(1) : 1;
}
