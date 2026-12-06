import { expect, type Locator, type Page, test } from "@playwright/test";

const phone = { width: 390, height: 844 };
const tabs = ["Activity", "Themes", "Project timeline", "By agent", "Busy hours"];

async function open(page: Page): Promise<Locator> {
  await page.goto("/");
  await expect(page.locator(".mash-welcome")).toHaveClass(/\breveal\b/);
  const band = page.locator("#welcome-insights");
  await band.locator(".insight-window").scrollIntoViewIfNeeded();
  await expect(band.locator("[data-reveal]")).toHaveClass(/\bshown\b/);
  return band;
}

/** The chart whose tab is chosen shows, and it alone. */
async function shows(band: Locator, index: number): Promise<void> {
  await expect(band.getByRole("radio", { name: tabs[index] })).toBeChecked();
  const panels = band.locator(".insight-panel");
  for (const [at] of tabs.entries()) {
    if (at === index) await expect(panels.nth(at)).toBeVisible();
    else await expect(panels.nth(at)).toBeHidden();
  }
}

test("the hero's window is Mash Insights: its figures and a chart of twelve weeks, as one image", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto("/");
  const shot = page.locator(".mash-hero .shot-window");
  await expect(shot).toHaveAccessibleName(/^Mash Insights in the dashboard: 308 conversations/);
  await expect(shot.locator(".shot-figures dt")).toHaveText(["308", "9.4k", "6", "3"]);
  // Twelve weeks, a bar each, every bar as tall as its week's conversations.
  const bars = shot.locator(".bar");
  await expect(bars).toHaveCount(12);
  const heights = await bars.evaluateAll((all) =>
    all.map((bar) => bar.getBoundingClientRect().height),
  );
  const plot = await shot.locator(".plot").evaluate((node) => node.getBoundingClientRect().height);
  expect((heights[0] ?? 0) / plot).toBeCloseTo(12 / 40, 2);
  expect((heights[10] ?? 0) / plot).toBeCloseTo(40 / 40, 2);
  await expect(shot.locator(".legend li")).toHaveText([
    "Antigravity",
    "Claude Code",
    "Codex",
    "GitHub Copilot",
    "Cursor",
    "OpenCode",
  ]);
  // A phone goes from the hero straight to the agents; the Insights band has the chart there.
  await page.setViewportSize(phone);
  await expect(shot).toBeHidden();
});

test("the Insights band follows the prompts: five charts, one shown, each an image with a name", async ({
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
  await expect(band.getByRole("radiogroup", { name: "Chart" }).getByRole("radio")).toHaveCount(5);
  await expect(band.locator(".insight-tabs label")).toHaveText(tabs);
  await shows(band, 0);
  await expect(band.getByRole("img", { name: /^Stacked bars: 308 conversations/ })).toBeVisible();
  // Insights is not in the downloads yet, and the band says so beside its link.
  await expect(band.locator(".insight-foot")).toContainText("installed from a source checkout");
  await expect(band.locator(".insight-foot a")).toHaveAttribute("href", "/insights/");
});

test("choosing a tab shows its chart, by a click or the arrow keys, and the window keeps its size", async ({
  page,
}) => {
  const band = await open(page);
  const size = () =>
    band.locator(".insight-window").evaluate((node) => node.getBoundingClientRect().height);
  const before = await size();
  await band.locator(".insight-tabs label").nth(1).click();
  await shows(band, 1);
  await expect(
    band.getByRole("img", { name: /^A stacked area of five recurring subjects/ }),
  ).toBeVisible();
  // The radio group's own keys move the choice.
  await page.keyboard.press("ArrowRight");
  await shows(band, 2);
  await expect(band.locator(".phases li")).toHaveCount(5);
  await page.keyboard.press("ArrowRight");
  await shows(band, 3);
  // The donut's shares are the chart's own figures and add up to all of them.
  const counts = await band.locator(".shares b").allTextContents();
  expect(counts.map(Number).reduce((sum, count) => sum + count, 0)).toBe(308);
  await page.keyboard.press("ArrowRight");
  await shows(band, 4);
  await expect(band.locator(".heat i")).toHaveCount(7 * 24);
  expect(await size()).toBeCloseTo(before, 1);
});

test("the charts turn by themselves while on screen, until the reader chooses one", async ({
  page,
}) => {
  await page.clock.install();
  const band = await open(page);
  // Keep the pointer off the window: pointing at it holds the chart.
  await page.mouse.move(0, 0);
  await shows(band, 0);
  await page.clock.runFor(5200);
  await shows(band, 1);
  await page.clock.runFor(5200);
  await shows(band, 2);
  // Off screen they wait.
  await page.locator("section.close").scrollIntoViewIfNeeded();
  await page.clock.runFor(12_000);
  await band.locator(".insight-window").scrollIntoViewIfNeeded();
  await shows(band, 2);
  // Marked held, it stays; let go, it goes on.
  const held = band.locator("[data-insights]");
  await held.evaluate((root) => root.setAttribute("data-hold", ""));
  await page.clock.runFor(12_000);
  await shows(band, 2);
  await held.evaluate((root) => root.removeAttribute("data-hold"));
  await page.clock.runFor(5200);
  await shows(band, 3);
  // A choice is the reader's: nothing turns after it.
  await band.locator(".insight-tabs label").first().click();
  await page.mouse.move(0, 0);
  await page.clock.runFor(30_000);
  await shows(band, 0);
});

test("with less motion asked for, the charts wait to be chosen", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.clock.install();
  const band = await open(page);
  await page.mouse.move(0, 0);
  await page.clock.runFor(16_000);
  await shows(band, 0);
});

test("without scripting the first chart shows and the tabs still choose", async ({ browser }) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("/");
  const band = page.locator("#welcome-insights");
  await shows(band, 0);
  for (const bar of await band.locator(".insight-panel").first().locator(".bar").all())
    await expect(bar).toHaveCSS("scale", "none");
  await band.locator(".insight-tabs label").nth(3).click();
  await shows(band, 3);
  await context.close();
});

test("the Insights bands fit a phone, with every week's bar and every third week named", async ({
  page,
}) => {
  await page.setViewportSize(phone);
  const band = await open(page);
  const chart = band.locator(".insight-panel").first();
  await expect(chart.locator(".bar")).toHaveCount(12);
  const named = await chart
    .locator(".x li")
    .evaluateAll((all) =>
      all
        .filter((week) => getComputedStyle(week).visibility === "visible")
        .map((week) => week.textContent),
    );
  expect(named).toEqual(["Sep 7", "Sep 28", "Oct 19", "Nov 9"]);
  for (const id of ["welcome-insights", "welcome-repeats", "welcome-ask"]) {
    const section = page.locator(`#${id}`);
    await section.scrollIntoViewIfNeeded();
    const widest = await section.evaluate((node) =>
      Math.max(
        ...[...node.querySelectorAll("*")]
          .filter((part) => !part.closest(".insight-tabs, pre"))
          .map((part) => part.getBoundingClientRect().right),
      ),
    );
    expect(widest).toBeLessThanOrEqual(phone.width);
  }
  // The row of tabs scrolls inside the window; the last one can still be reached.
  await band.locator(".insight-tabs label").last().click();
  await shows(band, 4);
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
  await expect(ways.locator("pre").first()).toContainText(
    "SELECT agent, count(*) AS conversations",
  );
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
