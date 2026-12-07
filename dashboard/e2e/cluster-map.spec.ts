import { mkdirSync } from "node:fs";
import process from "node:process";
import { expect, type Page, test } from "@playwright/test";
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
  // The picture as redrawn for the view, not the one carried along by a gesture.
  await expect(page.locator(".cluster-map .stage.moving")).toHaveCount(0);
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: `${shots}/${name}.png` });
}
/** The spread of the plotted points, in px: zooming grows it, their own size barely. */
async function spread(page: Page): Promise<{ span: number; size: number }> {
  return page.locator(".chart svg .chat_points path").evaluateAll((elements) => {
    const boxes = elements.slice(0, 400).map((element) => element.getBoundingClientRect());
    const xs = boxes.map((box) => box.x + box.width / 2);
    return {
      span: Math.max(...xs) - Math.min(...xs),
      size: boxes.reduce((sum, box) => sum + box.width, 0) / boxes.length,
    };
  });
}

test("a map of five thousand chats zooms from its groups to one chat and opens it", async ({
  page,
}) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.setViewportSize({ width: 1440, height: 1000 });
  await open(page, 5000);
  const map = page.getByRole("group", { name: "Related chat groups" });
  const points = map.locator(".chart svg .chat_points path");
  const all = map.locator(".chart svg path[role='graphics-symbol']");
  // Every analysed chat is drawn, not the 2,000 the server's chart holds.
  await expect(all).toHaveCount(5000, { timeout: 30_000 });
  const stage = map.locator(".stage");
  expect((await stage.boundingBox())?.height).toBeGreaterThanOrEqual(600);
  await shot(page, "1-overview");

  const zoom = map.getByRole("status", { name: "Zoom" });
  const zoomIn = map.getByRole("button", { name: "Zoom in", exact: true });
  const zoomOut = map.getByRole("button", { name: "Zoom out", exact: true });
  const whole = map.getByRole("button", { name: "Show the whole map", exact: true });
  await expect(zoom).toHaveText("100%");
  await expect(zoomOut).toBeDisabled();
  await expect(whole).toBeDisabled();
  const before = await spread(page);

  // Buttons, reached and pressed from the keyboard.
  await zoomIn.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(zoom).toHaveText("225%");
  await expect.poll(async () => (await spread(page)).span / before.span).toBeGreaterThan(2.2);
  // Once the view settles the points are redrawn near their own size.
  await expect.poll(async () => (await spread(page)).size / before.size).toBeLessThan(1.6);
  await expect(all).toHaveCount(5000);

  // Keys act on the map from any of its controls.
  await page.keyboard.press("+");
  await expect(zoom).toHaveText("338%");
  await page.keyboard.press("-");
  await expect(zoom).toHaveText("225%");

  // Ctrl and the wheel zoom around the pointer; the wheel alone scrolls the page.
  await stage.scrollIntoViewIfNeeded();
  const centre = async () => {
    const box = await stage.boundingBox();
    if (!box) throw new Error("The map has no box.");
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const { x, y } = await centre();
  await page.mouse.move(x, y);
  await page.mouse.wheel(0, 60);
  await expect(zoom).toHaveText("225%");
  await stage.scrollIntoViewIfNeeded();
  const held = await centre();
  await page.mouse.move(held.x, held.y);
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -100);
  await page.keyboard.up("Control");
  await expect(zoom).not.toHaveText("225%");

  // A drag moves the map and does not select the point it ends on.
  const first = points.first();
  const start = await first.boundingBox();
  await page.mouse.down();
  await page.mouse.move(held.x + 90, held.y + 40, { steps: 4 });
  await page.mouse.up();
  await expect.poll(async () => (await first.boundingBox())?.x).not.toBe(start?.x);
  await expect(map.getByRole("complementary")).toHaveCount(0);

  // A group's name brings its region into the frame.
  await whole.click();
  await expect(zoom).toHaveText("100%");
  await map.locator(".chart svg .group_labels text").first().click();
  await expect(zoom).not.toHaveText("100%");
  await shot(page, "2-zoomed-into-a-group");

  // A point is one chat: its title, its group and the way into it.
  const target = await points.evaluateAll((elements) => {
    const stage = document.querySelector(".cluster-map .stage")?.getBoundingClientRect();
    if (!stage) throw new Error("The map has no stage.");
    for (const element of elements) {
      const box = element.getBoundingClientRect();
      const x = box.x + box.width / 2;
      const y = box.y + box.height / 2;
      // Clear of the controls in its corner, and the topmost thing at its centre.
      if (
        x < stage.left + 20 ||
        x > stage.right - 240 ||
        y < stage.top + 60 ||
        y > stage.bottom - 20
      )
        continue;
      if (document.elementFromPoint(x, y) !== element) continue;
      const datum = (
        element as unknown as { __data__: { datum: { chat_id: string; title: string } } }
      ).__data__.datum;
      return { x, y, chat: datum.chat_id, title: datum.title };
    }
    throw new Error("No point is clear to click.");
  });
  await page.mouse.move(target.x, target.y);
  await expect(map.locator(".hover")).toContainText(target.title);
  await page.mouse.click(target.x, target.y);
  const card = map.getByRole("complementary", { name: "Selected chat" });
  await expect(card).toContainText(target.title);
  await shot(page, "3-selected-chat");
  const link = card.getByRole("link", { name: "Open chat" });
  await expect(link).toHaveAttribute(
    "href",
    new RegExp(`^#/chat/${target.chat}\\?node=[^&]+&message=$`),
  );
  await card.getByRole("button", { name: "View group", exact: true }).click();
  await expect(page.getByRole("dialog").getByRole("link").first()).toHaveAttribute(
    "href",
    /#\/chat\/made-up-\d+\?node=/,
  );
  await page.keyboard.press("Escape");
  await link.click();
  await expect(page).toHaveURL(new RegExp(`#/chat/${target.chat}\\?`));
  expect(errors).toEqual([]);
});

test("the semantic map zooms the same way and the map stays usable on a phone", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page, 600);
  await page.getByRole("radio", { name: "Map", exact: true }).click();
  const map = page.getByRole("group", { name: "Related chats", exact: true });
  const points = map.locator(".chart svg path[role='graphics-symbol']");
  await expect(points).toHaveCount(600);
  const zoom = map.getByRole("status", { name: "Zoom" });
  const centres = () =>
    points.evaluateAll((elements) =>
      elements.slice(0, 50).map((element) => {
        const box = element.getBoundingClientRect();
        return box.x + box.width / 2;
      }),
    );
  const before = await centres();
  await map.getByRole("button", { name: "Zoom in", exact: true }).click();
  await map.getByRole("button", { name: "Zoom in", exact: true }).click();
  await expect(zoom).toHaveText("225%");
  await expect
    .poll(async () => {
      const after = await centres();
      return (
        (Math.max(...after) - Math.min(...after)) / (Math.max(...before) - Math.min(...before))
      );
    })
    .toBeGreaterThan(2);
  await expect(points).toHaveCount(600);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  // Zoomed in, a finger moves the map; at the whole map it scrolls the page.
  await expect(map.locator(".stage")).toHaveCSS("touch-action", "none");
  await shot(page, "4-phone-semantic-map-zoomed");
  await page.keyboard.press("0");
  await expect(zoom).toHaveText("100%");
  await expect(map.locator(".stage")).toHaveCSS("touch-action", "pan-y");
  await page.getByRole("radio", { name: "Groups", exact: true }).click();
  await expect(page.getByRole("group", { name: "Related chat groups" })).toBeVisible();
  await shot(page, "5-phone-groups");
});
