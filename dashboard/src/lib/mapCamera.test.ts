import { describe, expect, it } from "vitest";
import {
  blendCamera,
  clampCamera,
  fitCamera,
  frameMove,
  framePlace,
  maxMapScale,
  panCamera,
  pointGrowth,
  sameCamera,
  toScreen,
  wholeMap,
  zoomCamera,
} from "./mapCamera";
import { fitName, flatViewState } from "./mapRender";

const frame = { width: 800, height: 500 };

describe("the map camera", () => {
  it("keeps the map position under the pointer where it is while zooming", () => {
    const anchor = framePlace(frame, 600, 120);
    const before = { u: 0.4, v: 0.6 };
    const start = toScreen(wholeMap, frame, before.u, before.v);
    expect(start).toEqual({ x: 560, y: 100 });
    const zoomed = zoomCamera(wholeMap, 3, framePlace(frame, start.x, start.y));
    expect(toScreen(zoomed, frame, before.u, before.v).x).toBeCloseTo(start.x);
    expect(toScreen(zoomed, frame, before.u, before.v).y).toBeCloseTo(start.y);
    expect(zoomCamera(zoomed, 1 / 3, anchor)).toEqual(wholeMap);
  });

  it("never shows less than the whole frame, nor zooms without bound", () => {
    expect(zoomCamera(wholeMap, 0.25)).toEqual(wholeMap);
    expect(zoomCamera(wholeMap, 1000).scale).toBe(maxMapScale);
    expect(clampCamera({ scale: Number.NaN, x: Number.NaN, y: 4 })).toEqual(wholeMap);
    expect(panCamera(wholeMap, frameMove(frame, 300, 300))).toEqual(wholeMap);
    const zoomed = zoomCamera(wholeMap, 2);
    // At twice the size the map moves at most half a frame either way.
    expect(panCamera(zoomed, frameMove(frame, 10_000, -10_000))).toEqual({ scale: 2, x: 1, y: 1 });
  });

  it("moves with the pointer, pixel for pixel", () => {
    const zoomed = zoomCamera(wholeMap, 4);
    const before = toScreen(zoomed, frame, 0.1, -0.2);
    const after = toScreen(panCamera(zoomed, frameMove(frame, 30, -12)), frame, 0.1, -0.2);
    expect(after.x - before.x).toBeCloseTo(30);
    expect(after.y - before.y).toBeCloseTo(-12);
  });

  it("brings a group's extent to the middle of the frame", () => {
    const camera = fitCamera({ left: 0.2, right: 0.4, bottom: -0.6, top: -0.4 }, 0.8);
    expect(camera.scale).toBeCloseTo(8);
    const middle = toScreen(camera, frame, 0.3, -0.5);
    expect(middle.x).toBeCloseTo(400);
    expect(middle.y).toBeCloseTo(250);
    // A lone chat is not magnified without bound.
    expect(fitCamera({ left: 0, right: 0, bottom: 0, top: 0 }).scale).toBeLessThanOrEqual(16);
  });

  it("glides between views and arrives exactly", () => {
    const goal = zoomCamera(wholeMap, 8, { x: 0.5, y: -0.5 });
    expect(sameCamera(blendCamera(wholeMap, goal, 0), wholeMap)).toBe(true);
    expect(sameCamera(blendCamera(wholeMap, goal, 1), goal)).toBe(true);
    // Zoom changes at an even pace: halfway is the geometric middle.
    expect(blendCamera(wholeMap, goal, 0.5).scale).toBeCloseTo(Math.sqrt(8));
  });

  it("gives deck.gl the same view as the overlay", () => {
    const camera = { scale: 3, x: 0.5, y: -0.25 };
    const { target, zoom } = flatViewState(camera, frame);
    // deck.gl's orthographic view, y up: the target sits mid-frame, a unit is 2^zoom px.
    const u = 0.2;
    const v = -0.1;
    const position = [(u * frame.width) / 2, (v * frame.height) / 2];
    const x = frame.width / 2 + ((position[0] ?? 0) - target[0]) * 2 ** zoom;
    const y = frame.height / 2 - ((position[1] ?? 0) - target[1]) * 2 ** zoom;
    const screen = toScreen(camera, frame, u, v);
    expect(x).toBeCloseTo(screen.x);
    expect(y).toBeCloseTo(screen.y);
  });

  it("cuts a long group name to fit with an ellipsis", () => {
    const measure = (text: string) => text.length * 7;
    expect(fitName("Short", 100, measure)).toBe("Short");
    const cut = fitName("A very long group name that will not fit", 100, measure);
    expect(cut.endsWith("…")).toBe(true);
    expect(measure(cut)).toBeLessThanOrEqual(100);
  });

  it("grows points slowly as the map zooms", () => {
    expect(pointGrowth(wholeMap)).toBe(1);
    expect(pointGrowth({ scale: 10, x: 0, y: 0 })).toBeGreaterThan(2);
    expect(pointGrowth({ scale: 10, x: 0, y: 0 })).toBeLessThan(4);
  });
});
