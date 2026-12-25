import { expect, type Locator, test } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { fitsViewport, mockShell, rail } from "./shell";

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  if (!found) throw new Error("not on screen");
  return found;
}
function overlaps(
  a: { x: number; y: number; width: number; height: number },
  b: { x: number; y: number; width: number; height: number },
): boolean {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
}

for (const [route, context, active] of [
  ["", ".home-context", "Overview"],
  ["search", ".sx-l", "Chats"],
  ["search?q=token", ".sx-l", "Search"],
  ["search?q=xyzzyplugh", ".sx-l", "Search"],
  ["chat/sign-in-tokens", ".sess", "Chats"],
  ["graph", ".ge-context", "Graph"],
] as const) {
  test(`the shell on #/${route} has an icon rail and context column`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`http://127.0.0.1:8000/#/${route}`);
    const railFrame = page.locator("#rail");
    await expect(railFrame).toBeVisible({ timeout: 15_000 });
    await expect(railFrame).toHaveCSS("width", "56px");
    await expect(railFrame.locator(".rail-slot")).toHaveCount(12);
    await expect(railFrame.locator(".rail-slot").filter({ hasText: /\S/ })).toHaveCount(0);
    await expect(railFrame.locator('.rail-slot[aria-current="page"]')).toHaveAccessibleName(active);
    await expect(railFrame.getByRole("link", { name: "Ragabond home" })).toBeVisible();
    await expect(railFrame.getByRole("img", { name: "Machine watcher" })).toBeVisible();
    await expect(page.locator(context).first()).toHaveCSS("width", "300px");
    await expect(page.locator("#top")).toHaveCount(0);
  });
}

test("on a phone the rail mark and search remain available", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mockShell(page);
  await page.goto("/");
  await expect(page.getByRole("link", { name: "Ragabond home" })).toBeVisible();
  await rail(page).getByRole("button", { name: "Search", exact: true }).click();
  await expect(page.locator("#q")).toBeFocused();
  expect(await fitsViewport(page)).toBe(true);
});

for (const [width, height] of [
  [1440, 900],
  [390, 844],
] as const) {
  test(`floating controls leave a chat's last message clear at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await mockShell(page);
    await page.goto("/#/chat/chat-0?node=machine-0");
    const last = page.locator("#message-m11");
    await expect(last).toBeInViewport();
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    const jumps = await page
      .getByRole("navigation", { name: "Chat ends" })
      .getByRole("button")
      .all();
    const floating = await Promise.all(jumps.map(box));
    expect(floating.length).toBe(width > 800 ? 2 : 0);
    await expect(page.locator("#mashy-fab")).toHaveCount(0);
    const actions = await last.locator(".cp").all();
    expect(actions.length).toBeGreaterThan(0);
    for (const target of [last, ...actions]) {
      const area = await box(target);
      for (const control of floating) expect(overlaps(area, control)).toBe(false);
    }
  });
}

test("the shell keeps its rail and context sizes with the Bondito band open", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("http://127.0.0.1:8000/#/");
  const railFrame = page.locator("#rail");
  await expect(railFrame).toBeVisible({ timeout: 15_000 });
  await railFrame.getByRole("button", { name: "Bondito", exact: true }).click();
  await expect(page.getByRole("region", { name: "Bondito" })).toBeVisible();
  await expect(railFrame).toHaveCSS("width", "56px");
  await expect(railFrame.locator(".rail-slot").filter({ hasText: /\S/ })).toHaveCount(0);
  await expect(page.locator(".home-context")).toHaveCSS("width", "300px");
  await expect(page.locator("#top, #mashy-fab")).toHaveCount(0);
});

test("Bondito leaves the Memory preview alongside the rail", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await mockShell(page);
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [recordFixture()], next_offset: null } }),
  );
  await page.goto("/#/records");
  const pane = page.locator(".mem-p");
  await expect(pane).toBeVisible();
  await rail(page).getByRole("button", { name: "Bondito", exact: true }).click();
  const band = page.getByRole("region", { name: "Bondito" });
  expect(overlaps(await box(pane), await box(band))).toBe(false);
});

// The floating controls' column must not crowd the transcript out: at a
// tablet's width the list beside it starts hidden and the actions fit on
// one row, and on a phone a reply runs as wide as a prompt.
test("a chat keeps a readable measure at 1024px", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await mockShell(page);
  await page.goto("/#/chat/chat-0?node=machine-0");
  await expect(page.locator("#message-m11")).toBeAttached();
  const log = await box(page.locator(".log"));
  expect(log.width).toBeGreaterThanOrEqual(600);
  const tops = await page
    .locator(".chat-h .acts > *")
    .evaluateAll(
      (items) => new Set(items.map((item) => Math.round(item.getBoundingClientRect().top))).size,
    );
  expect(tops).toBe(1);
  // The list is a click away, and beside the transcript it leaves it room.
  await page.getByRole("button", { name: "Show session list" }).click();
  await expect(page.locator(".sess")).toBeVisible();
  expect((await box(page.locator(".log"))).width).toBeGreaterThanOrEqual(360);
});

test("on a phone a reply runs as wide as a prompt", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mockShell(page);
  await page.goto("/#/chat/chat-0?node=machine-0");
  const rightEdge = (id: string) =>
    page.locator(`#message-${id}`).evaluate((element) => {
      const text = element.querySelector("p") ?? element;
      const range = document.createRange();
      range.selectNodeContents(text);
      return Math.max(...[...range.getClientRects()].map((line) => line.right));
    });
  const prompt = await box(page.locator("#message-m0"));
  const reply = await rightEdge("m1");
  // Text wraps short of the box by up to a word; a gutter would be 76px.
  expect(prompt.x + prompt.width - reply).toBeLessThan(60);
});
