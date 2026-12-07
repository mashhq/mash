import { describe, expect, it } from "vitest";
import {
  clampViewport,
  fitViewport,
  maxMapScale,
  panViewport,
  pinchViewport,
  wholeMap,
  zoomViewport,
} from "./mapViewport";

/** Where a map position (a share of the unzoomed map) appears in the frame. */
const shown = (view: { scale: number; x: number; y: number }, x: number, y: number) => ({
  x: x * view.scale + view.x,
  y: y * view.scale + view.y,
});

describe("map viewport", () => {
  it("zooms about the anchor and keeps the map position under it in place", () => {
    const anchor = { x: 0.7, y: 0.3 };
    const once = zoomViewport(wholeMap, 2, anchor);
    expect(once.scale).toBe(2);
    // The position under the anchor before the zoom is still under it.
    expect(shown(once, 0.7, 0.3).x).toBeCloseTo(0.7);
    expect(shown(once, 0.7, 0.3).y).toBeCloseTo(0.3);
    const twice = zoomViewport(once, 3, anchor);
    expect(twice.scale).toBe(6);
    expect(shown(twice, 0.7, 0.3).x).toBeCloseTo(0.7);
    const back = zoomViewport(twice, 1 / 6, anchor);
    expect(back).toEqual(wholeMap);
  });

  it("never shows less than the whole map or more than the limit", () => {
    expect(zoomViewport(wholeMap, 0.25)).toEqual(wholeMap);
    expect(zoomViewport(wholeMap, 1000).scale).toBe(maxMapScale);
    expect(clampViewport({ scale: Number.NaN, x: Number.NaN, y: 4 })).toEqual(wholeMap);
  });

  it("stops a pan at the map's edges", () => {
    const view = zoomViewport(wholeMap, 2);
    expect(view).toEqual({ scale: 2, x: -0.5, y: -0.5 });
    expect(panViewport(view, 0.2, -0.1)).toEqual({ scale: 2, x: -0.3, y: -0.6 });
    // The left edge of the map cannot come further right than the frame's.
    expect(panViewport(view, 5, 0).x).toBe(0);
    expect(panViewport(view, -5, -5)).toEqual({ scale: 2, x: -1, y: -1 });
    expect(panViewport(wholeMap, 0.4, 0.4)).toEqual(wholeMap);
  });

  it("follows two fingers apart and across", () => {
    const from = [
      { x: 0.4, y: 0.5 },
      { x: 0.6, y: 0.5 },
    ] as const;
    const apart = pinchViewport(
      wholeMap,
      from,
      [
        { x: 0.3, y: 0.5 },
        { x: 0.7, y: 0.5 },
      ],
      1.5,
    );
    expect(apart.scale).toBeCloseTo(2);
    // The position between the fingers stays between them.
    expect(shown(apart, 0.5, 0.5).x).toBeCloseTo(0.5);
    const moved = pinchViewport(
      apart,
      from,
      [
        { x: 0.5, y: 0.6 },
        { x: 0.7, y: 0.6 },
      ],
      1.5,
    );
    expect(moved.scale).toBeCloseTo(apart.scale);
    expect(moved.x - apart.x).toBeCloseTo(0.1);
    expect(moved.y - apart.y).toBeCloseTo(0.1);
    // Fingers that start on one spot change nothing.
    const still = [from[0], from[0]] as const;
    expect(pinchViewport(apart, still, still, 1.5)).toEqual(apart);
  });

  it("fits a region in the middle of the frame", () => {
    const view = fitViewport({ x: 0.25, y: 0.6 }, { x: 0.05, y: 0.08 });
    expect(view.scale).toBeCloseTo(0.42 / 0.08);
    expect(shown(view, 0.25, 0.6).x).toBeCloseTo(0.5);
    expect(shown(view, 0.25, 0.6).y).toBeCloseTo(0.5);
    // A region at the map's corner stays inside the map.
    const corner = fitViewport({ x: 0.02, y: 0.02 }, { x: 0.02, y: 0.02 });
    expect(corner.x).toBe(0);
    expect(corner.y).toBe(0);
    expect(fitViewport({ x: 0.5, y: 0.5 }, { x: 0, y: 0 }).scale).toBe(maxMapScale);
  });
});
