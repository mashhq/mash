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

test("the prompts come first under the hero: ten quoted messages, each to a named agent", async ({
  page,
}) => {
  const band = await open(page);
  await expect(page.locator(".mash-welcome > :first-child")).toHaveAttribute("id", "welcome-asks");
  await expect(band.getByRole("heading", { level: 2 })).toHaveText("See what Mash can do");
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
  await expect(band.locator(".rail-foot a")).toHaveAttribute("href", "/pick-up-work/");
});

for (const reducedMotion of ["no-preference", "reduce"] as const)
  test(`the rail turns by itself, with motion set to ${reducedMotion}, stops for a touch and then goes on`, async ({
    page,
  }) => {
    await page.emulateMedia({ reducedMotion });
    await page.setViewportSize(phone);
    const band = await open(page);
    const before = await left(band);
    await expect.poll(async () => (await left(band)) - before).toBeGreaterThan(20);
    // A tap stops it, resting on a card's edge.
    await track(band).dispatchEvent("pointerdown");
    await expect(band.locator("[data-rail]")).not.toHaveClass(/\brail-turning\b/);
    const rested = await left(band);
    const width = await step(band);
    expect(Math.abs(rested / width - Math.round(rested / width))).toBeLessThan(0.02);
    // It stays put while the finger is down, however long that is.
    await page.waitForTimeout(3200);
    expect(await left(band)).toBe(rested);
    // Let go and left alone, it turns again from where it was.
    await track(band).dispatchEvent("pointerup");
    await expect(band.locator("[data-rail]")).toHaveClass(/\brail-turning\b/, { timeout: 6000 });
    await expect.poll(async () => (await left(band)) - rested).toBeGreaterThan(20);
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
  // Every prompt comes round: a lap on from a card is the same card.
  const shown = () =>
    track(band).evaluate((node) => {
      const edge =
        node.getBoundingClientRect().left + Number.parseFloat(getComputedStyle(node).paddingLeft);
      const at = [...node.children].find(
        (card) => Math.abs(card.getBoundingClientRect().left - edge) < 3,
      );
      return at?.querySelector(".ask-says")?.textContent ?? "";
    });
  await expect.poll(shown).not.toBe("");
  const start = await shown();
  for (let click = 0; click < 10; click += 1) {
    await next.click();
    await expect.poll(shown).not.toBe("");
    await page.waitForTimeout(450);
  }
  await expect.poll(shown).toBe(start);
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
