import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.route("**/timeline-regression", (route) =>
    route.fulfill({
      contentType: "text/html",
      body: `<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"></head><body><main style="padding:16px"><div id="timeline"></div></main><script type="module">
      import '/src/styles.ts';
      import { mount } from '/node_modules/.vite/deps/svelte.js';
      import ProjectTimeline from '/src/components/ProjectTimeline.svelte';
      import { recurringTimeline } from '/src/components/ProjectTimeline.fixtures.ts';
      import { defaultThemePresentation } from '/src/lib/themeControls.ts';
      const noop = () => {};
      const result = location.hash === '#dense-fortnight'
        ? recurringTimeline(350, {topicCount: 50, topicsPerPeriod: 50})
        : recurringTimeline(10000, {focusChanges: location.hash === '#markers'});
      mount(ProjectTimeline, { target: document.getElementById('timeline'), props: {
        result, presentation: defaultThemePresentation(), scope: 'local', busy: false,
        onpresentation: noop, onchange: noop, onsettings: noop, onrefresh: noop, onsave: noop, onback: noop
      }});
    </script></body></html>`,
    }),
  );
});

test("summaries that remain grouped after zoom focus their chronological phase", async ({
  page,
}) => {
  await page.goto("/timeline-regression#dense-fortnight");
  const group = page.locator(".phase-group").first();
  await expect(group).toHaveAccessibleName(/2 separate phases · explore first phase/);
  await group.focus();
  await page.keyboard.press("Space");
  const list = page.locator(".phase-list");
  await expect(list).toBeVisible();
  await expect(page.locator(".phase-band")).toHaveCount(200);
  await expect(list.locator('.story-phase[data-value="recurring-0"]')).toBeFocused();
  await expect(page.locator("aside").getByRole("link").first()).toHaveAttribute(
    "href",
    /recurring-message-0/,
  );
  await list.getByRole("button", { name: "Next entries" }).click();
  await group.focus();
  await page.keyboard.press("Enter");
  await expect(list.locator('.story-phase[data-value="recurring-0"]')).toBeFocused();
  await list.getByRole("button", { name: "Next entries" }).click();
  await group.click();
  await expect(list.locator('.story-phase[data-value="recurring-0"]')).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Space");
  await expect(page.locator("aside").getByRole("link").first()).toHaveAttribute(
    "href",
    /recurring-message-1/,
  );
});

test("dense phases zoom to exact spans and remain keyboard selectable", async ({ page }) => {
  await page.goto("/timeline-regression");
  await expect(page.locator(".phase-group")).toHaveCount(5);
  await expect(page.locator(".navigation")).toContainText("2026");
  await expect(page.locator(".navigation")).toContainText("2036");
  await expect(page.locator(".story-phase")).toHaveCount(0);
  const group = page.getByRole("radio", { name: /2000 separate phases/ }).first();
  await group.focus();
  await page.keyboard.press("Space");
  await expect(page.locator(".phase-group")).toHaveCount(0);
  await expect(page.locator(".phase-band")).toHaveCount(35);
  await expect(page.locator('.phase-band[data-state="on"]')).toBeFocused();
  const spans = await page
    .locator(".phase-track")
    .first()
    .locator(".phase-band")
    .evaluateAll((bands) =>
      bands.map((band) => ({
        left: band.getBoundingClientRect().left,
        right: band.getBoundingClientRect().right,
      })),
    );
  expect(spans[1]?.left).toBeGreaterThan(spans[0]?.right ?? 0);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Space");
  await expect(page.locator("aside").getByRole("link").first()).toHaveAttribute(
    "href",
    /recurring-message-5/,
  );
});

test("phone pagination reaches the phase ceiling with bounded controls and source evidence", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/timeline-regression");
  const story = page.locator(".mobile-story");
  await expect(story.locator(".story-phase")).toHaveCount(30);
  await expect(page.locator(".phase-band")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Selection details" })).toHaveCount(1);
  await story.getByRole("button", { name: "Next entries" }).click();
  await story.getByRole("radio").first().click();
  await expect(story.getByRole("link").first()).toHaveAttribute("href", /recurring-message-30/);
  await page.getByRole("spinbutton", { name: "Timeline page" }).fill("334");
  await page.getByRole("spinbutton", { name: "Timeline page" }).press("Tab");
  await expect(story.getByRole("radio")).toHaveCount(10);
  await story.getByRole("radio").last().click();
  await expect(story.getByRole("link").first()).toHaveAttribute("href", /recurring-message-9999/);
  await expect(story.getByRole("region", { name: "Selection details" })).toContainText("2036");
  await expect(story.getByRole("button", { name: "Next entries" })).toBeDisabled();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(page.locator(".mobile-story")).toHaveCount(0);
  await expect(page.locator("aside").getByRole("link").first()).toHaveAttribute(
    "href",
    /recurring-message-9999/,
  );
  await page.getByRole("radio", { name: "Two weeks", exact: true }).click();
  await expect(page.getByRole("button", { name: "Next week", exact: true })).toBeDisabled();
  await expect(page.locator('.phase-band[data-state="on"]')).toHaveCount(1);
});

test("every phase remains reachable across chronological pages", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/timeline-regression");
  await expect(page.locator(".story-phase")).toHaveCount(30);
  const ids = await page.evaluate(async () => {
    const visited: string[] = [];
    for (let index = 0; index < 334; index += 1) {
      visited.push(
        ...[...document.querySelectorAll<HTMLElement>(".story-phase")].map(
          (item) => item.dataset.value ?? "",
        ),
      );
      const next = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
        (button) => button.textContent?.trim() === "Next entries",
      );
      next?.click();
      await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    }
    return visited;
  });
  expect(ids).toEqual(Array.from({ length: 10000 }, (_, index) => `recurring-${index}`));
  await expect(page.locator(".story-phase")).toHaveCount(10);
});

test("dense focus changes remain available with their dated source evidence", async ({ page }) => {
  await page.goto("/timeline-regression#markers");
  await expect(page.locator(".marker-summary")).toContainText("2000 changes");
  await page.getByRole("button", { name: "Browse phases and changes" }).click();
  const list = page.locator(".phase-list");
  await expect(list.getByRole("navigation")).toContainText("of 12000");
  const marker = list.getByRole("radio", { name: /Change in focus/ }).first();
  await marker.focus();
  await page.keyboard.press("Space");
  await expect(page.locator("aside").getByRole("heading", { name: "What changed" })).toBeVisible();
  await expect(page.locator("aside").getByRole("link").first()).toHaveAttribute(
    "href",
    /recurring-message-0/,
  );
});
