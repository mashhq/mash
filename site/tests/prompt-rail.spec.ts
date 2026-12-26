import { expect, type Locator, type Page, test } from "@playwright/test";

const phone = { width: 390, height: 844 };

/** Opens the landing page with the prompts' rail running and on screen. */
async function open(page: Page): Promise<Locator> {
  await page.goto("/");
  await expect(page.locator(".mash-welcome")).toHaveClass(/\breveal\b/);
  const band = page.locator("#welcome-asks");
  await band.locator("[data-rail-track]").scrollIntoViewIfNeeded();
  await expect(band.locator("[data-rail-go]")).toBeVisible();
  return band;
}

const track = (band: Locator) => band.locator("[data-rail-track]");
const left = (band: Locator) => track(band).evaluate((node) => node.scrollLeft);
/** How far the rail is from either real end, in pixels. */
const room = (band: Locator) =>
  track(band).evaluate((node) =>
    Math.min(node.scrollLeft, node.scrollWidth - node.clientWidth - node.scrollLeft),
  );
/** The distance from a card to the next, in pixels. */
const step = (band: Locator) =>
  track(band).evaluate((node) => {
    const [first, second] = node.children;
    return (second as HTMLElement).offsetLeft - (first as HTMLElement).offsetLeft;
  });

test("the prompts come straight after the agents row: ten quoted messages, each to a named agent", async ({
  page,
}) => {
  const band = await open(page);
  await expect(page.locator(".mash-welcome > :nth-child(2)")).toHaveAttribute("id", "welcome-asks");
  await expect(band.getByRole("heading", { level: 2 })).toHaveText("See what Ragabond can do");
  const cards = band.locator(".ask-card:not([aria-hidden])");
  await expect(cards).toHaveCount(10);
  await expect(cards.first().locator(".ask-says")).toHaveText(
    "To Codex: Pick up where Claude and I left off last night.",
  );
  // The agent is named for a screen reader and drawn, faint, for the eye.
  const agents = await cards.locator(".sr-only").allTextContents();
  expect(new Set(agents).size).toBe(6);
  for (const card of await cards.all()) {
    await expect(card.locator(".ask-mark svg")).toHaveCount(1);
    await expect(card.locator(".ask-quote")).toHaveText("“");
  }
  await expect(band.locator(".rail-foot a")).toHaveAttribute("href", "/plugin/#workflow-skills");
});

/** How far the cards have travelled leftwards, by sliding or by scrolling, in pixels. */
const travelled = (band: Locator) =>
  track(band).evaluate((node) => -(node.children[20] as HTMLElement).getBoundingClientRect().left);
/** How far the rail is from resting with a card at its left edge, in pixels. */
const off = (band: Locator) =>
  track(band).evaluate((node) => {
    const edge =
      node.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(node).paddingLeft);
    return Math.min(
      ...[...node.children].map((card) => Math.abs(card.getBoundingClientRect().left - edge)),
    );
  });

for (const reducedMotion of ["no-preference", "reduce"] as const)
  test(`the rail turns by itself, with motion set to ${reducedMotion}, rests only while it is held`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion });
    await page.setViewportSize(phone);
    const band = await open(page);
    // A card's width goes by in about five seconds, in steps finer than a pixel.
    const before = await travelled(band);
    await page.waitForTimeout(1000);
    const inASecond = (await travelled(band)) - before;
    expect(inASecond).toBeGreaterThan(40);
    expect(inASecond).toBeLessThan(110);
    // The browser draws the turn: the rail's own scroll position stays where it was.
    const scrolledTo = await left(band);
    await page.waitForTimeout(300);
    expect(await left(band)).toBe(scrolledTo);
    // A mouse button down rests it where it is, without a jump, however long it stays.
    const moving = await travelled(band);
    await track(band).dispatchEvent("pointerdown", { pointerType: "mouse" });
    await expect(band.locator("[data-rail]")).toHaveClass(/\brail-resting\b/);
    expect(Math.abs((await travelled(band)) - moving)).toBeLessThan(12);
    // The pause takes hold on the next frame: measure once it has.
    await page.waitForTimeout(150);
    const rested = await travelled(band);
    await page.waitForTimeout(1500);
    expect(Math.abs((await travelled(band)) - rested)).toBeLessThan(0.5);
    // Let go, and it turns again at once from where it was.
    await track(band).dispatchEvent("pointerup", { pointerType: "mouse" });
    await expect(band.locator("[data-rail]")).not.toHaveClass(/\brail-resting\b/, { timeout: 200 });
    await page.waitForTimeout(600);
    expect((await travelled(band)) - rested).toBeGreaterThan(20);
  });

test.describe("on a phone", () => {
  test.use({ hasTouch: true, viewport: phone });
  test("the rail goes on turning after a real tap or swipe, which also focuses and hovers it", async ({
    page,
  }) => {
    const band = await open(page);
    const box = await track(band).boundingBox();
    if (!box) throw new Error("The rail is not on screen");
    // A tap, as a finger makes it: touch, then the mouse events a phone adds, and focus.
    const rested = await travelled(band);
    await page.touchscreen.tap(box.x + 120, box.y + 80);
    // Nothing waits: within half a second of the tap it has moved on.
    await expect(band.locator("[data-rail]")).toHaveClass(/\brail-turning\b/);
    await expect(band.locator("[data-rail]")).not.toHaveClass(/\brail-resting\b/, { timeout: 200 });
    await page.waitForTimeout(500);
    expect((await travelled(band)) - rested).toBeGreaterThan(20);
    // An arrow moves the cards on a card's width while the belt goes on under them.
    const before = await travelled(band);
    await band.locator('[data-rail-go] [data-step="1"]').tap();
    await expect(band.locator("[data-rail]")).not.toHaveClass(/\brail-resting\b/, { timeout: 200 });
    await page.waitForTimeout(900);
    expect((await travelled(band)) - before).toBeGreaterThan(200);
  });
});

test("the rail is a ring: its arrows never switch off and neither end is reached", async ({
  page,
}) => {
  await page.setViewportSize(phone);
  const band = await open(page);
  const previous = band.locator('button[data-step="-1"]');
  const next = band.locator('button[data-step="1"]');
  for (const button of [previous, next]) {
    let nearest = Number.POSITIVE_INFINITY;
    // Faster than the rail can come to rest between clicks, and well over a lap.
    for (let click = 0; click < 40; click += 1) {
      await button.click();
      await page.waitForTimeout(90);
      nearest = Math.min(nearest, await room(band));
    }
    expect(nearest).toBeGreaterThan(await step(band));
    await expect(button).toBeEnabled();
  }
  // Every prompt comes round: ten cards on is one lap, which is the same
  // place in the ring. The belt goes on meanwhile, by transform, so the lap
  // is read from the track's own scroll position.
  const lap = await track(band).evaluate(
    (node) =>
      (node.children[10] as HTMLElement).offsetLeft - (node.children[0] as HTMLElement).offsetLeft,
  );
  await page.waitForTimeout(600);
  const start = await left(band);
  for (let click = 0; click < 10; click += 1) {
    await next.click();
    await page.waitForTimeout(450);
  }
  await page.waitForTimeout(300);
  const round = ((((await left(band)) - start) % lap) + lap) % lap;
  expect(Math.min(round, lap - round)).toBeLessThan(3);
});

test.describe("without scripting", () => {
  test.use({ javaScriptEnabled: false });
  test("the ten prompts show once, in a rail that scrolls by itself", async ({ page }) => {
    await page.setViewportSize(phone);
    await page.goto("/");
    const band = page.locator("#welcome-asks");
    await expect(band.locator(".ask-card")).toHaveCount(10);
    await expect(band.locator("[data-rail-go]")).toBeHidden();
    await track(band).evaluate((node) => node.scrollBy({ left: 400, behavior: "instant" }));
    expect(await left(band)).toBeGreaterThan(0);
  });
});
