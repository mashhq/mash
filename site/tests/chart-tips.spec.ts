import { expect, type Locator, type Page, test } from "@playwright/test";

// The Insights charts' tooltips (src/chartTips.ts): drawn by the page's
// script over charts that read whole without it.

async function card(page: Page, name: string): Promise<Locator> {
  await page.goto("/");
  await expect(page.locator(".mash-welcome")).toHaveClass(/\breveal\b/);
  const band = page.locator("#welcome-insights");
  await band.locator("[data-rail]").scrollIntoViewIfNeeded();
  await expect(band.locator("[data-reveal]")).toHaveClass(/\bshown\b/);
  const found = band
    .locator(".viz-card")
    .filter({ has: page.locator(".viz-h span", { hasText: name }) });
  // The page's deferred script marks each chart once its tips are wired.
  await expect(found.locator("[data-tips]").first()).toHaveClass(/\btips-live\b/);
  await found.evaluate((node) => node.scrollIntoView({ block: "center", inline: "start" }));
  await expect(found).toBeInViewport({ ratio: 0.9 });
  // Scrolling puts a tip away, so wait for the rail to come to rest.
  await band.locator("[data-rail-track]").evaluate(
    (node) =>
      new Promise<void>((resolve) => {
        let last = -1;
        let still = 0;
        const look = () => {
          still = node.scrollLeft === last ? still + 1 : 0;
          last = node.scrollLeft;
          if (still >= 10) resolve();
          else requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      }),
  );
  return found;
}

/** The tooltip's box, and whether it lies inside the screen. */
async function inside(page: Page, tip: Locator): Promise<boolean> {
  const box = await tip.boundingBox();
  const size = page.viewportSize();
  return (
    !!box &&
    !!size &&
    box.x >= 0 &&
    box.y >= 0 &&
    box.x + box.width <= size.width &&
    box.y + box.height <= size.height
  );
}

test.describe("with a mouse", () => {
  test.use({ viewport: { width: 1280, height: 900 } });

  // Flaky in CI only; tracked in mash-3ij2.
  test.fixme("a heatmap cell names its day, hour and prompts, and Escape puts it away", async ({
    page,
  }) => {
    const heatmap = await card(page, "Heatmap");
    const tip = heatmap.locator("[data-chart-tip]");
    await expect(tip).toBeHidden();
    // Tuesday is the second row; 4 PM its seventeenth cell.
    // A late scroll from the page settling puts a tip away, so point again until it shows.
    await expect(async () => {
      await heatmap
        .locator(".heat i")
        .nth(24 + 16)
        .hover();
      await expect(tip).toBeVisible({ timeout: 1000 });
    }).toPass();
    await expect(tip).toHaveText(/^Tuesday 4 PM · \d+ prompts$/);
    expect(await inside(page, tip)).toBe(true);
    await page.keyboard.press("Escape");
    await expect(tip).toBeHidden();
  });

  // Flaky in CI only; tracked in mash-3ij2.
  test.fixme("a week's bar gives its total and each agent's share; a legend item lights its agent", async ({
    page,
  }) => {
    const activity = await card(page, "Activity");
    const tip = activity.locator("[data-chart-tip]");
    await expect(async () => {
      await activity.locator(".col").nth(10).hover();
      await expect(tip.locator("b")).toHaveText("Week of Nov 16 · 40 conversations", {
        timeout: 1000,
      });
      await expect(activity.locator(".col").nth(10)).toHaveClass(/\btip-on\b/, { timeout: 1000 });
    }).toPass();
    await expect(tip.locator(".row")).toHaveText([
      "Claude Code14",
      "Codex13",
      "Cursor5",
      "GitHub Copilot2",
      "Other agents6",
    ]);
    // The other weeks step back while one is pointed at (the pointed-at column
    // carries tip-on; the stylesheet dims the rest), checked by class because a
    // fade under load lags behind the state that drives it.
    await expect(activity.locator(".col.tip-on")).toHaveCount(1);
    await activity.locator(".legend li", { hasText: "Codex" }).hover();
    await expect(activity.locator(".bar i[data-series='1']").first()).toHaveClass(/\blit\b/);
    await expect(activity.locator(".bar i[data-series='0']").first()).not.toHaveClass(/\blit\b/);
    await page.mouse.move(0, 0);
    await expect(tip).toBeHidden();
    await expect(activity.locator(".bar i.lit")).toHaveCount(0);
  });

  test("the area gives the week under the pointer, and a phase its dates and what it was", async ({
    page,
  }) => {
    const themes = await card(page, "Themes over time");
    const tip = themes.locator("[data-chart-tip]");
    await themes.locator(".hits li").nth(4).hover();
    await expect(tip.locator("b")).toHaveText("Week of Oct 5 · 34 turns");
    await expect(tip.locator(".row").first()).toHaveText("Sign-in and tokens9");
    const timeline = await card(page, "Project timeline");
    const phase = timeline.locator("[data-chart-tip]");
    await timeline.locator(".band-of").nth(2).hover();
    await expect(phase).toHaveText(
      "webhooks · signingOct 12 to Nov 7Signed and verified billing webhooks",
    );
  });

  test("with the focus, the arrow keys step through the cells", async ({ page }) => {
    const heatmap = await card(page, "Heatmap");
    const tip = heatmap.locator("[data-chart-tip]");
    const chart = heatmap.getByRole("img");
    await chart.focus();
    await page.keyboard.press("ArrowRight");
    await expect(tip).toHaveText(/^Monday 1 AM · /);
    await page.keyboard.press("ArrowDown");
    await expect(tip).toHaveText(/^Tuesday 1 AM · /);
    await expect(chart).toHaveAttribute("aria-describedby", /^chart-tip-/);
    await page.keyboard.press("Escape");
    await expect(tip).toBeHidden();
    await expect(chart).toBeFocused();
  });
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a tap shows a tip inside the screen, a second tap or a tap elsewhere puts it away", async ({
    page,
  }) => {
    const heatmap = await card(page, "Heatmap");
    const tip = heatmap.locator("[data-chart-tip]");
    // Sunday 11 PM, the last cell, at the screen's right edge.
    const cell = heatmap.locator(".heat i").last();
    await cell.tap();
    await expect(tip).toHaveText(/^Sunday 11 PM · \d+ prompts?$/);
    expect(await inside(page, tip)).toBe(true);
    await cell.tap();
    await expect(tip).toBeHidden();
    await heatmap.locator(".heat i").first().tap();
    await expect(tip).toHaveText(/^Monday 12 AM · /);
    expect(await inside(page, tip)).toBe(true);
    await heatmap.locator(".viz-h").tap();
    await expect(tip).toBeHidden();
  });
});

test("without scripting no chart is a stop for the keyboard and no tip is shown", async ({
  browser,
}) => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto("/");
  const band = page.locator("#welcome-insights");
  await expect(band.locator("[data-tips]")).toHaveCount(4);
  await expect(band.locator("[data-tips][tabindex]")).toHaveCount(0);
  await expect(band.locator("[data-chart-tip]").first()).toBeHidden();
  await context.close();
});
