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
 * Somewhere on the map with a point under it: the points are drawn with
 * WebGL, so a mouse looks for one, outward from the middle of a box, the
 * way a reader would, until the map names the chat under it.
 */
export async function findPoint(
  page: Page,
  map: Locator,
  around?: { x: number; y: number },
  /** Also clear this far to the right, for a tap beside the point. */
  beside = 0,
): Promise<{ x: number; y: number; title: string }> {
  const stage = await mapReady(map);
  await stage.evaluate((element) => element.scrollIntoView({ block: "center" }));
  const box = await stage.boundingBox();
  if (!box) throw new Error("The map has no box.");
  // A group's chats are around its name.
  const names = map.locator(".stage .label");
  const name = (await names.count()) ? await names.first().boundingBox() : null;
  const centre =
    around ??
    (name
      ? { x: name.x + name.width / 2, y: name.y + name.height / 2 }
      : { x: box.x + box.width / 2, y: box.y + box.height / 2 });
  const hover = map.locator(".hover strong");
  for (let ring = 0; ring < 30; ring += 1) {
    const steps = Math.max(1, ring * 4);
    for (let step = 0; step < steps; step += 1) {
      const angle = (step / steps) * Math.PI * 2;
      const x = centre.x + Math.cos(angle) * ring * 7;
      const y = centre.y + Math.sin(angle) * ring * 7;
      // Clear of the controls and the frame's edge.
      if (
        x < box.x + 20 ||
        x > box.x + box.width - 20 ||
        y < box.y + 64 ||
        y > box.y + box.height - 20
      )
        continue;
      // Not under the controls or the chat's card.
      const clear = await page.evaluate(
        ([x, y, beside]) =>
          [0, beside].every(
            (offset) =>
              !document
                .elementFromPoint((x ?? 0) + (offset ?? 0), y ?? 0)
                ?.closest("[data-map-ui]"),
          ),
        [x, y, beside],
      );
      if (!clear) continue;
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
  }
  throw new Error("No point found on the map.");
}
