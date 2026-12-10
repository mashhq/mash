import { expect, type Locator, type Page, test } from "@playwright/test";

const phone = { width: 390, height: 844 };
const kinds = [
  "Related chats",
  "Project timeline",
  "Activity",
  "Themes over time",
  "Word cloud",
  "Shares",
  "Heatmap",
];

async function open(page: Page): Promise<Locator> {
  await page.goto("/");
  await expect(page.locator(".mash-welcome")).toHaveClass(/\breveal\b/);
  const band = page.locator("#welcome-insights");
  await band.locator("[data-rail]").scrollIntoViewIfNeeded();
  await expect(band.locator("[data-reveal]")).toHaveClass(/\bshown\b/);
  return band;
}

/**
 * Resolves once a rail has stayed still for six frames: its scroll position,
 * and where its first card is on the page, which a late layout change on the
 * page (an image arriving, the scroll animations refreshing) can also move.
 */
async function restingScroll(track: Locator): Promise<void> {
  await track.evaluate(
    (node) =>
      new Promise<void>((resolve) => {
        const where = () =>
          `${node.scrollLeft} ${node.firstElementChild?.getBoundingClientRect().left ?? 0}`;
        let last = where();
        let still = 0;
        const look = () => {
          const now = where();
          still = now === last ? still + 1 : 0;
          last = now;
          if (still >= 6) resolve();
          else requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      }),
  );
}

test("the hero's window shows one picture, the map of related chats, and none of the dashboard", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto("/");
  const shot = page.locator(".mash-hero .shot-window");
  await expect(shot).toHaveAccessibleName(/^A map from Mash Insights of 140 chats grouped/);
  await expect(shot.locator(".shot-title")).toHaveText(
    "Chats that belong together140 chats · 5 groups",
  );
  // Every chat is a point: the five groups' and the eleven in none.
  await expect(shot.locator("circle.chat")).toHaveCount(140);
  await expect(shot.locator(".map li b")).toHaveText([
    "sign-in · tokens",
    "checkout · tests",
    "billing · webhooks",
    "mobile · release",
    "docs · onboarding",
  ]);
  // No tabs, filters or buttons of the dashboard's are drawn around it.
  await expect(shot.locator(".shot-page > *")).toHaveCount(2);
  // A phone goes from the hero straight to the agents; the Insights band has the map there.
  await page.setViewportSize(phone);
  await expect(shot).toBeHidden();
});

test("the Insights band follows the prompts: a rail of seven pictures, each named and an image", async ({
  page,
}) => {
  const band = await open(page);
  await expect(page.locator(".mash-welcome > :nth-child(3)")).toHaveAttribute(
    "id",
    "welcome-insights",
  );
  await expect(band.getByRole("heading", { level: 2 })).toHaveText(
    "See how you work with your agents.",
  );
  const cards = band.locator(".viz-card");
  await expect(cards.locator(".viz-h span")).toHaveText(kinds);
  for (const card of await cards.all())
    await expect(card.getByRole("img")).toHaveAccessibleName(/\w{3}/);
  // The first cards are the map of related chats and the project's timeline.
  await expect(cards.nth(0).getByRole("img")).toHaveAccessibleName(/^A map of 140 chats/);
  await expect(cards.nth(1).locator(".bands li")).toHaveCount(5);
  await expect(cards.nth(1).locator(".changes i")).toHaveCount(4);
  // Insights comes with the Mash service, so the band names no extra step; its link is under the rail.
  await expect(band.locator(".head")).not.toContainText("source checkout");
  await expect(band.locator(".rail-foot a")).toHaveAttribute("href", "/insights/");
});

test("the rail's buttons step through the pictures, and the charts' figures agree", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  const band = await open(page);
  const cards = band.locator(".viz-card");
  const next = band.getByRole("button", { name: /^Next/ });
  await expect(cards.nth(0)).toBeInViewport({ ratio: 0.9 });
  await expect(cards.nth(4)).not.toBeInViewport({ ratio: 0.9 });
  const rail = band.locator("[data-rail]");
  const track = band.locator("[data-rail-track]");
  // Each press brings the next card to the rail's edge. Each card is judged
  // once the smooth scroll has come to rest (a card passes through the
  // viewport on its way), and with the rail back in the middle of the
  // screen: to press a button that is moving with the band's own animation,
  // Playwright retries with the button scrolled to the top or bottom of the
  // screen, which can leave the cards above the viewport (in CI, card 1 at a
  // ratio of 0.12 for five seconds).
  for (let step = 1; step <= 4; step += 1) {
    const before = await track.evaluate((node) => node.scrollLeft);
    await next.click();
    await expect.poll(() => track.evaluate((node) => node.scrollLeft)).not.toBe(before);
    await restingScroll(track);
    await rail.evaluate((node) => node.scrollIntoView({ block: "center" }));
    await expect(cards.nth(step)).toBeInViewport({ ratio: 0.9 });
  }
  // Twelve weeks, a bar each, every bar as tall as its week's conversations.
  const bars = cards.nth(2).locator(".bar");
  await expect(bars).toHaveCount(12);
  const heights = await bars.evaluateAll((all) =>
    all.map((bar) => bar.getBoundingClientRect().height),
  );
  const plot = await cards
    .nth(2)
    .locator(".plot")
    .evaluate((node) => node.getBoundingClientRect().height);
  expect((heights[0] ?? 0) / plot).toBeCloseTo(12 / 40, 2);
  expect((heights[10] ?? 0) / plot).toBeCloseTo(40 / 40, 2);
  // The donut's shares add up to every conversation.
  const counts = await cards.nth(5).locator(".shares b").allTextContents();
  expect(counts.map(Number).reduce((sum, count) => sum + count, 0)).toBe(308);
  await expect(cards.nth(6).locator(".heat i")).toHaveCount(7 * 24);
});

test("without scripting every picture is drawn and the rail still scrolls", async ({ browser }) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("/");
  const band = page.locator("#welcome-insights");
  await expect(band.locator(".viz-card")).toHaveCount(7);
  for (const bar of await band.locator(".bar").all()) await expect(bar).toHaveCSS("scale", "none");
  for (const chat of await band.locator(".viz-maps > :first-child circle.chat").all())
    await expect(chat).toHaveCSS("opacity", /^(1|0\.55)$/);
  const track = band.locator("[data-rail-track]");
  expect(await track.evaluate((node) => node.scrollWidth > node.clientWidth)).toBe(true);
  await context.close();
});

test("the Insights bands fit a phone: a tall map, phases named over their bands, every third week named", async ({
  page,
}) => {
  await page.setViewportSize(phone);
  const band = await open(page);
  const cards = band.locator(".viz-card");
  // The map is drawn wide and tall; a phone shows the tall one.
  await expect(cards.nth(0).locator(".viz-maps > :first-child")).toBeHidden();
  await expect(cards.nth(0).locator(".viz-maps > :last-child")).toBeVisible();
  // A phase's name stands over its band, whole.
  await cards.nth(1).scrollIntoViewIfNeeded();
  for (const name of await cards.nth(1).locator(".phase").all()) {
    await expect(name).toBeVisible();
    expect(await name.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  }
  const named = await cards
    .nth(2)
    .locator(".x li")
    .evaluateAll((all) =>
      all
        .filter((week) => getComputedStyle(week).visibility === "visible")
        .map((week) => week.textContent),
    );
  expect(named).toEqual(["Sep 7", "Sep 28", "Oct 19", "Nov 9"]);
  // Nothing in a card reaches past it.
  for (const card of await cards.all()) {
    const over = await card.evaluate((node) => {
      const edge = node.getBoundingClientRect();
      // A group's glow is clipped by the map; its own box is not what is drawn.
      return [...node.querySelectorAll("*:not(circle, line)")].filter((part) => {
        const box = part.getBoundingClientRect();
        return box.width > 0 && (box.right > edge.right + 1 || box.left < edge.left - 1);
      }).length;
    });
    expect(over).toBe(0);
  }
  for (const id of ["welcome-repeats", "welcome-ask"]) {
    const widest = await page
      .locator(`#${id}`)
      .evaluate((node) =>
        Math.max(
          ...[...node.querySelectorAll("*")]
            .filter((part) => !part.closest("pre"))
            .map((part) => part.getBoundingClientRect().right),
        ),
      );
    expect(widest).toBeLessThanOrEqual(phone.width);
  }
});

test("a repeated instruction leads to a memory or a skill, and three ways lead to the guide", async ({
  page,
}) => {
  await page.goto("/");
  const repeats = page.locator("#welcome-repeats");
  await expect(repeats.getByRole("heading", { level: 2 })).toHaveText(
    "Said it nine times? Say it once.",
  );
  await expect(repeats.getByRole("img")).toHaveAccessibleName(
    /^The Repeated instructions report in Mash Insights/,
  );
  await expect(repeats.locator(".repeats li")).toHaveCount(4);
  await expect(repeats.locator(".repeats li.on .pill")).toHaveText([
    "Prepare memory",
    "Draft skill",
  ]);
  await expect(repeats.locator("a.more")).toHaveAttribute(
    "href",
    "/insights/#start-with-a-useful-question",
  );
  const ways = page.locator("#welcome-ask");
  await expect(ways.getByRole("heading", { level: 2 })).toHaveText(
    "Ask your agent. Or write the SQL yourself.",
  );
  await expect(ways.locator(".way-h b")).toHaveText([
    "In your agent",
    "In the dashboard",
    "In Python",
  ]);
  // The SQL and the Python are highlighted: their keywords are coloured apart from their names.
  const sql = ways.locator("pre").first();
  await expect(sql).toContainText("SELECT agent, count(*) AS chats");
  const colours = await sql
    .locator(".ec-line span")
    .evaluateAll((parts) => new Set(parts.map((part) => getComputedStyle(part).color)).size);
  expect(colours).toBeGreaterThan(1);
  await expect(ways.locator("pre").last()).toContainText("from mash import insights");
  // Each card's link lands on a heading the Insights guide really has.
  for (const link of await ways.locator("a.more").all()) {
    const href = (await link.getAttribute("href")) ?? "";
    const guide = await page.context().newPage();
    await guide.goto(href);
    await expect(guide.locator(`#${href.split("#")[1]}`)).toBeVisible();
    await guide.close();
  }
});
