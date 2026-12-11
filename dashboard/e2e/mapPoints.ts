import { expect, type Locator, type Page } from "@playwright/test";

/** Waits until a cluster map has drawn its points and stopped gliding. */
export async function mapReady(map: Locator): Promise<Locator> {
  const stage = map.locator(".stage");
  await expect(stage).toHaveAttribute("data-map-ready", "", { timeout: 30_000 });
  await expect(stage).not.toHaveAttribute("data-gliding", "");
  return stage;
}

/** The map's zoom, as a share of the whole map. */
export async function mapScale(map: Locator): Promise<number> {
  return Number(await map.locator(".stage").getAttribute("data-scale"));
}

/**
 * Somewhere on the map with a point under it. The points are drawn with
 * WebGL, so the test looks at the picture the way a reader does: it takes
 * one of the map, finds the dots drawn on its ground, nearest the middle
 * first, and moves the mouse onto them until the map names the chat under it.
 */
export async function findPoint(
  page: Page,
  map: Locator,
  /** Also clear this far to the right, for a tap beside the point. */
  beside = 0,
): Promise<{ x: number; y: number; title: string }> {
  const stage = await mapReady(map);
  await stage.evaluate((element) => element.scrollIntoView({ block: "center" }));
  const box = await stage.boundingBox();
  if (!box) throw new Error("The map has no box.");
  const picture = (await stage.screenshot({ scale: "css" })).toString("base64");
  const dots = await page.evaluate(drawnDots, { picture, box, beside });
  const hover = map.locator(".hover strong");
  for (const { x, y } of dots.slice(0, 40)) {
    await page.mouse.move(x, y);
    // The map looks for the point under the pointer on its next frame.
    await page.evaluate(
      () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
    );
    // The card describes the point under the pointer now, not one passed on the way.
    const named = await map
      .locator(".hover")
      .evaluateAll(
        (elements, at) =>
          elements.some(
            (element) =>
              Math.abs(Number.parseFloat((element as HTMLElement).style.left) - at.x) < 1 &&
              Math.abs(Number.parseFloat((element as HTMLElement).style.top) - at.y) < 1,
          ),
        { x: x - box.x, y: y - box.y },
      );
    if (named) return { x, y, title: (await hover.textContent()) ?? "" };
  }
  throw new Error(`No point found on the map among ${dots.length} drawn dots.`);
}

/**
 * Runs in the page: the places in a picture of the map that differ from its
 * ground (its most common colour), one per few pixels, nearest the middle
 * first, leaving out the group names, the controls, the chat's card and the
 * frame's edge.
 */
async function drawnDots({
  picture,
  box,
  beside,
}: {
  picture: string;
  box: { x: number; y: number; width: number; height: number };
  beside: number;
}): Promise<{ x: number; y: number }[]> {
  const bytes = Uint8Array.from(atob(picture), (letter) => letter.charCodeAt(0));
  const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const context = canvas.getContext("2d");
  if (!context) return [];
  context.drawImage(bitmap, 0, 0);
  const { data, width, height } = context.getImageData(0, 0, bitmap.width, bitmap.height);
  const step = 3;
  const colour = (x: number, y: number) => {
    const at = (y * width + x) * 4;
    return [data[at] ?? 0, data[at + 1] ?? 0, data[at + 2] ?? 0] as const;
  };
  const counts = new Map<string, number>();
  for (let y = 0; y < height; y += step)
    for (let x = 0; x < width; x += step) {
      const key = colour(x, y).join();
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  const ground = ([...counts].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "0,0,0")
    .split(",")
    .map(Number);
  const names = [...document.querySelectorAll(".stage .label")].map((name) =>
    name.getBoundingClientRect(),
  );
  const middle = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const dots: { x: number; y: number; distance: number }[] = [];
  for (let y = 0; y < height; y += step)
    for (let x = 0; x < width; x += step) {
      const [r, g, b] = colour(x, y);
      if (
        Math.abs(r - (ground[0] ?? 0)) +
          Math.abs(g - (ground[1] ?? 0)) +
          Math.abs(b - (ground[2] ?? 0)) <
        60
      )
        continue;
      const place = { x: box.x + x + 0.5, y: box.y + y + 0.5 };
      // Clear of the controls and the frame's edge.
      if (x < 20 || x > box.width - 20 || y < 64 || y > box.height - 20) continue;
      if (
        names.some(
          (name) =>
            place.x > name.left - 4 &&
            place.x < name.right + 4 &&
            place.y > name.top - 4 &&
            place.y < name.bottom + 4,
        )
      )
        continue;
      // Not under the controls or the chat's card.
      if (
        [0, beside].some((offset) =>
          document.elementFromPoint(place.x + offset, place.y)?.closest("[data-map-ui]"),
        )
      )
        continue;
      dots.push({ ...place, distance: Math.hypot(place.x - middle.x, place.y - middle.y) });
    }
  return dots.sort((a, b) => a.distance - b.distance);
}
