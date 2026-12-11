import { describe, expect, it } from "vitest";
import { circlePoints, goingDown, hidden } from "./tuck";

const page = (top: number) => ({ top, viewport: 800, height: 4000 });

describe("whether the reader is scrolling down", () => {
  it("follows the direction the reader moves in", () => {
    expect(goingDown(false, 100, page(140))).toBe(true);
    expect(goingDown(true, 140, page(120))).toBe(false);
    expect(goingDown(true, 140, page(140))).toBe(true);
  });
  it("is never so at either end of the page", () => {
    expect(goingDown(true, 10, page(0))).toBe(false);
    expect(goingDown(false, 3100, page(3200))).toBe(false);
    // Rubber-banding past either end.
    expect(goingDown(true, 10, page(-30))).toBe(false);
  });
  it("ignores the page jumping by itself", () => {
    expect(goingDown(false, 100, page(1500))).toBe(false);
    expect(goingDown(true, 1500, page(400))).toBe(true);
  });
});

describe("where the circle is checked for a control under it", () => {
  it("samples its middle and four points inside its rim", () => {
    const points = circlePoints(300, 700, 56);
    expect(points[0]).toEqual([328, 728]);
    for (const [x, y] of points) {
      expect(Math.hypot(x - 328, y - 728)).toBeLessThan(28);
    }
    expect(new Set(points.map((point) => point.join()))).toHaveProperty("size", 5);
  });
});

describe("how much of a control the circle hides", () => {
  const circle = { left: 300, top: 700, width: 56, height: 56 };
  it("is most of a button its size and a corner of a wide row", () => {
    expect(hidden({ left: 300, top: 700, width: 56, height: 56 }, circle)).toBe(1);
    expect(hidden({ left: 280, top: 690, width: 80, height: 40 }, circle)).toBeGreaterThan(0.5);
    expect(hidden({ left: 0, top: 690, width: 374, height: 60 }, circle)).toBeLessThan(0.25);
    expect(hidden({ left: 0, top: 0, width: 100, height: 100 }, circle)).toBe(0);
  });
});
