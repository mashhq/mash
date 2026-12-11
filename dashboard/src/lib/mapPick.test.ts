import { describe, expect, it } from "vitest";
import { clusterScaleFixture } from "../stories/clusterScaleFixture";
import { completeClusterCharts, mapChats } from "./clusterMap";
import { type Frame, type MapCamera, toScreen, wholeMap, zoomCamera } from "./mapCamera";
import { drawnSize, type MapLayout } from "./mapLayout";
import { pointGrid, pointNear } from "./mapPick";
import { regionLayout } from "./mapRegions";
import { defaultThemePresentation } from "./themeControls";
import { chartRows } from "./themeGroups";
import { presentThemes } from "./themePresentation";
import { parseThemeResult } from "./themes";

const frame = { width: 1200, height: 720 };

function layoutOf(count: number): MapLayout {
  const original = parseThemeResult(clusterScaleFixture(Date.UTC(2026, 11, 7), count));
  const shown = presentThemes(completeClusterCharts(original), {
    ...defaultThemePresentation(),
    show_ungrouped: true,
  });
  const chart = shown.charts.groups;
  if (!chart) throw new Error("Missing groups");
  return regionLayout(chartRows(chart), mapChats(original, chartRows(chart)), frame);
}

/** Every point read in turn, as the answer the grid must give. */
function nearestByHand(
  layout: MapLayout,
  camera: MapCamera,
  area: Frame,
  x: number,
  y: number,
  reach: number,
): number | null {
  let best: number | null = null;
  let bestGap = Number.POSITIVE_INFINITY;
  for (let index = 0; index < layout.rows.length; index += 1) {
    const at = toScreen(camera, area, layout.u[index] ?? 0, layout.v[index] ?? 0);
    const gap = Math.max(0, Math.hypot(at.x - x, at.y - y) - drawnSize(layout, index, camera) / 2);
    if (gap <= reach && (gap < bestGap || (gap === bestGap && index > (best ?? -1)))) {
      best = index;
      bestGap = gap;
    }
  }
  return best;
}

describe("finding the point under the pointer", () => {
  const layout = layoutOf(5000);
  const grid = pointGrid(layout);

  it("files every point once", () => {
    expect([...grid.points].sort((a, b) => a - b)).toEqual(layout.rows.map((_, index) => index));
    expect(grid.start.at(-1)).toBe(5000);
  });

  it("finds what reading every point finds, at every zoom", () => {
    const cameras = [
      wholeMap,
      zoomCamera(wholeMap, 2.5, { x: 0.3, y: -0.2 }),
      zoomCamera(wholeMap, 12, { x: -0.5, y: 0.4 }),
      zoomCamera(wholeMap, 40, { x: 0.1, y: 0.1 }),
    ];
    let found = 0;
    for (const camera of cameras) {
      for (let step = 0; step < 400; step += 1) {
        // Places beside points, at every distance up to past a finger's reach, and an even spread over the frame.
        const point = (step * 613) % layout.rows.length;
        const beside = toScreen(camera, frame, layout.u[point] ?? 0, layout.v[point] ?? 0);
        const off = (step % 30) - 3;
        const places = [
          { x: beside.x + off * 0.8, y: beside.y - off * 0.6 },
          {
            x: ((step * 37) % 400) * (frame.width / 400),
            y: ((step * 91) % 400) * (frame.height / 400),
          },
        ];
        for (const [{ x, y }, reach] of places.flatMap((place) =>
          [8, 22].map((reach) => [place, reach] as const),
        )) {
          const expected = nearestByHand(layout, camera, frame, x, y, reach);
          expect(pointNear(grid, layout, camera, frame, x, y, reach)).toBe(expected);
          if (expected !== null) found += 1;
        }
      }
    }
    // The comparison covers places with a point near them, not only empty ground.
    expect(found).toBeGreaterThan(1000);
  });

  it("finds a point at its own middle", () => {
    const camera = zoomCamera(wholeMap, 6, { x: 0.2, y: 0.2 });
    const index = layout.rows.findIndex((_, at) => {
      const place = toScreen(camera, frame, layout.u[at] ?? 0, layout.v[at] ?? 0);
      return place.x > 0 && place.y > 0 && place.x < frame.width && place.y < frame.height;
    });
    const place = toScreen(camera, frame, layout.u[index] ?? 0, layout.v[index] ?? 0);
    const found = pointNear(grid, layout, camera, frame, place.x, place.y, 0);
    expect(found).not.toBeNull();
    const at = toScreen(camera, frame, layout.u[found ?? 0] ?? 0, layout.v[found ?? 0] ?? 0);
    expect(Math.hypot(at.x - place.x, at.y - place.y)).toBeLessThanOrEqual(
      drawnSize(layout, found ?? 0, camera) / 2,
    );
  });

  it("finds nothing far from every point, or on an empty frame", () => {
    expect(pointNear(grid, layout, wholeMap, frame, -500, -500, 8)).toBeNull();
    expect(pointNear(grid, layout, wholeMap, { width: 0, height: 0 }, 10, 10, 8)).toBeNull();
  });
});
