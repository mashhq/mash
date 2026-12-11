import { mkdirSync } from "node:fs";
import process from "node:process";
import { type CDPSession, expect, type Page } from "@playwright/test";
import { findPoint, mapReady, mapScale } from "./mapPoints";
import { test } from "./routes";
import { fixture } from "./themes.fixture";

// Where the pictures of a run go when asked for; they show made-up chats only.
const shots = process.env.MASH_CLUSTER_MAP_SHOTS;

async function open(page: Page, count: number): Promise<void> {
  await fixture(page);
  await page.route("**/api/insights/analysis", async (route) => {
    if (route.request().postDataJSON().request.action !== "clusters") return route.fallback();
    const result = await page.evaluate(async (count) => {
      const path = "/src/stories/clusterScaleFixture.ts";
      const { clusterScaleFixture } = await import(/* @vite-ignore */ path);
      return clusterScaleFixture(Date.now(), count);
    }, count);
    await route.fulfill({ json: result });
  });
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "Find related chats", exact: true }).click();
}
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: `${shots}/${name}.png` });
}
/** Where the first group's name is drawn: it moves with the map. */
async function firstLabel(page: Page): Promise<{ x: number; y: number; text: string }> {
  const label = page.locator(".cluster-map .stage .label").first();
  const box = await label.boundingBox();
  if (!box) throw new Error("The map names no group.");
  return {
    x: box.x + box.width / 2,
    y: box.y + box.height / 2,
    text: (await label.textContent()) ?? "",
  };
}

test("a map of five thousand chats zooms from its groups to one chat and opens it", async ({
  page,
}) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.setViewportSize({ width: 1440, height: 1000 });
  await open(page, 5000);
  const map = page.getByRole("group", { name: "Related chat groups" });
  const stage = await mapReady(map);
  // Every analysed chat is drawn, not the 2,000 the server's chart holds.
  await expect(stage).toHaveAttribute("data-points", "5000");
  expect((await stage.boundingBox())?.height).toBeGreaterThanOrEqual(600);
  await expect(map.locator("canvas")).toHaveCount(1);
  await shot(page, "1-overview");

  const zoom = map.getByRole("status", { name: "Zoom" });
  const zoomIn = map.getByRole("button", { name: "Zoom in", exact: true });
  const zoomOut = map.getByRole("button", { name: "Zoom out", exact: true });
  const whole = map.getByRole("button", { name: "Show the whole map", exact: true });
  await expect(zoom).toHaveText("100%");
  await expect(zoomOut).toBeDisabled();
  await expect(whole).toBeDisabled();

  // Buttons, reached and pressed from the keyboard.
  await zoomIn.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(zoom).toHaveText("256%");
  // Keys act on the map from any of its controls.
  await page.keyboard.press("+");
  await expect(zoom).toHaveText("410%");
  await page.keyboard.press("-");
  await expect(zoom).toHaveText("256%");
  await page.keyboard.press("0");
  await expect(zoom).toHaveText("100%");

  // The wheel alone scrolls the page and says how to zoom.
  await stage.scrollIntoViewIfNeeded();
  const centre = async () => {
    const box = await stage.boundingBox();
    if (!box) throw new Error("The map has no box.");
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const { x, y } = await centre();
  await page.mouse.move(x, y);
  const scrolled = await page.evaluate(() => scrollY);
  await page.mouse.wheel(0, 120);
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(scrolled);
  await expect(map.getByRole("status").filter({ hasText: "Ctrl + scroll to zoom" })).toBeVisible();
  await expect(zoom).toHaveText("100%");

  // Ctrl and the wheel zoom around the pointer, and leave the page where it is.
  await stage.scrollIntoViewIfNeeded();
  const held = await centre();
  await page.mouse.move(held.x, held.y);
  const still = await page.evaluate(() => scrollY);
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -100);
  await page.mouse.wheel(0, -100);
  await page.keyboard.up("Control");
  await expect.poll(() => mapScale(map)).toBeGreaterThan(2);
  expect(await page.evaluate(() => scrollY)).toBe(still);

  // A drag moves the map, and does not select the point it ends on.
  await mapReady(map);
  const before = await firstLabel(page);
  await page.mouse.move(held.x, held.y);
  await page.mouse.down();
  await page.mouse.move(held.x + 90, held.y + 40, { steps: 6 });
  await page.mouse.up();
  const after = await firstLabel(page);
  if (after.text === before.text) {
    expect(after.x - before.x).toBeCloseTo(90, -1);
    expect(after.y - before.y).toBeCloseTo(40, -1);
  }
  await expect(map.getByRole("complementary")).toHaveCount(0);

  // The whole map again, then a group's name brings its chats into the frame.
  await whole.click();
  await expect(zoom).toHaveText("100%");
  const name = await firstLabel(page);
  await page.mouse.click(name.x, name.y);
  await expect.poll(() => mapScale(map)).toBeGreaterThan(1.5);
  await shot(page, "2-zoomed-into-a-group");

  // A point is one chat: its title, its group and the way into it.
  const target = await findPoint(page, map);
  await page.mouse.click(target.x, target.y);
  const card = map.getByRole("complementary", { name: "Selected chat" });
  await expect(card).toContainText(target.title);
  await expect(map.locator(".ring")).toHaveCount(1);
  await shot(page, "3-selected-chat");
  const link = card.getByRole("link", { name: "Open chat" });
  await expect(link).toHaveAttribute("href", /^#\/chat\/made-up-\d+\?node=[^&]+&message=$/);
  await card.getByRole("button", { name: "View group", exact: true }).click();
  await expect(page.getByRole("dialog").getByRole("link").first()).toHaveAttribute(
    "href",
    /#\/chat\/made-up-\d+\?node=/,
  );
  await page.keyboard.press("Escape");
  await link.click();
  await expect(page).toHaveURL(/#\/chat\/made-up-\d+\?/);
  expect(errors).toEqual([]);
});

/** Fingers on the map, through the browser's own touch input. */
async function fingers(
  session: CDPSession,
  type: "touchStart" | "touchMove" | "touchEnd",
  points: readonly { x: number; y: number }[],
): Promise<void> {
  await session.send("Input.dispatchTouchEvent", {
    type,
    touchPoints: points.map((point, id) => ({ x: point.x, y: point.y, id })),
  });
}

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test("one finger scrolls the page, two move the map, and Tap to explore lets one move it", async ({
    page,
  }) => {
    await open(page, 600);
    await page.getByRole("radio", { name: "Map", exact: true }).click();
    const map = page.getByRole("group", { name: "Related chats", exact: true });
    const stage = await mapReady(map);
    await expect(stage).toHaveAttribute("data-points", "600");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await expect(stage).toHaveCSS("touch-action", "pan-x pan-y");
    await stage.scrollIntoViewIfNeeded();
    const box = await stage.boundingBox();
    if (!box) throw new Error("The map has no box.");
    const mid = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    const session = await page.context().newCDPSession(page);

    // Two fingers spreading apart zoom the map and leave the page where it is.
    const top = await page.evaluate(() => scrollY);
    await fingers(session, "touchStart", [
      { x: mid.x - 30, y: mid.y },
      { x: mid.x + 30, y: mid.y },
    ]);
    for (let step = 1; step <= 6; step += 1)
      await fingers(session, "touchMove", [
        { x: mid.x - 30 - step * 15, y: mid.y },
        { x: mid.x + 30 + step * 15, y: mid.y },
      ]);
    await fingers(session, "touchEnd", []);
    await expect.poll(() => mapScale(map)).toBeGreaterThan(2);
    expect(await page.evaluate(() => scrollY)).toBe(top);

    // One finger, sideways, leaves the map alone and says how to move it.
    const zoomed = await mapScale(map);
    const label = await firstLabel(page);
    await fingers(session, "touchStart", [mid]);
    for (let step = 1; step <= 5; step += 1)
      await fingers(session, "touchMove", [{ x: mid.x + step * 12, y: mid.y }]);
    await fingers(session, "touchEnd", []);
    await expect(map.getByRole("status").filter({ hasText: "two fingers" })).toBeVisible();
    expect(await mapScale(map)).toBe(zoomed);
    expect((await firstLabel(page)).x).toBeCloseTo(label.x, 0);

    // Exploring, one finger moves it.
    await map.getByRole("button", { name: "Tap to explore" }).click();
    await expect(stage).toHaveCSS("touch-action", "none");
    const start = await firstLabel(page);
    await fingers(session, "touchStart", [mid]);
    for (let step = 1; step <= 5; step += 1)
      await fingers(session, "touchMove", [{ x: mid.x + step * 12, y: mid.y + step * 4 }]);
    await fingers(session, "touchEnd", []);
    const moved = await firstLabel(page);
    if (moved.text === start.text) expect(moved.x - start.x).toBeCloseTo(60, -1);
    await shot(page, "4-phone-exploring");

    // A tap opens the chat under it, even beside a small point.
    await map.getByRole("button", { name: "Done" }).click();
    await expect(stage).toHaveCSS("touch-action", "pan-x pan-y");
    await page.getByRole("button", { name: "Show the whole map" }).click();
    await mapReady(map);
    const point = await findPoint(page, map, undefined, 6);
    await page.touchscreen.tap(point.x + 6, point.y);
    await expect(map.getByRole("complementary", { name: "Selected chat" })).toBeVisible();
    await shot(page, "5-phone-selected");
  });
});
