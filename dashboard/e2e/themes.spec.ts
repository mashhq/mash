import { readFile } from "node:fs/promises";
import { expect, type Page, test } from "@playwright/test";
import type { ThemeOptions } from "../src/lib/themes";

function requestedOptions(value: unknown): ThemeOptions {
  return (value as { request: ThemeOptions }).request;
}

async function fixture(page: Page, longTitle = ""): Promise<void> {
  await page.addInitScript(() => {
    let change: ((event: MessageEvent) => void) | undefined;
    class Events {
      addEventListener(_name: string, handler: (event: MessageEvent) => void) {
        change = handler;
      }
      close() {}
    }
    Object.defineProperty(window, "EventSource", { value: Events });
    Object.defineProperty(window, "themeHistoryChanged", {
      value: () =>
        change?.(
          new MessageEvent("change", {
            data: JSON.stringify({ node: null, chats: [], all: true, records: true }),
          }),
        ),
    });
  });
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/insights/status")
      return route.fulfill({
        json: { available: true, message: "Ready", default_scope: "local", shared_available: true },
      });
    if (["/api/insights/chats", "/api/insights/analysis", "/api/insights/reports"].includes(path)) {
      const body: unknown = route.request().postDataJSON();
      const response = await page.evaluate(
        async ({ path, body, longTitle }) => {
          const fixturePath = "/src/demo/themes.ts";
          const modelPath = "/src/lib/themes.ts";
          const fixtures = await import(/* @vite-ignore */ fixturePath);
          const { parseThemeOptions } = await import(/* @vite-ignore */ modelPath);
          const request = body as { action?: string; request?: unknown } | null;
          if (path.endsWith("/chats")) return fixtures.themeCatalogFixture(Date.now());
          if (path.endsWith("/analysis")) {
            const result = fixtures.themeFixture(parseThemeOptions(request?.request), Date.now());
            if (longTitle && result.units?.length) result.units[0].title = longTitle;
            return result;
          }
          if (request?.action === "list")
            return { reports: fixtures.themeSavedFixtures(), deleted: null };
          return (
            fixtures.themeDemo(path, request, Date.now())?.body ?? { reports: [], deleted: null }
          );
        },
        { path, body, longTitle },
      );
      return route.fulfill({ json: response });
    }
    if (path === "/api/session")
      return route.fulfill({ json: { required: false, signed_in: false } });
    if (path === "/api/setup") return route.fulfill({ status: 404 });
    if (path === "/api/chats")
      return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
    if (path === "/api/services/fleet")
      return route.fulfill({ json: { enabled: false, revision: null, actions: [], services: [] } });
    return route.fulfill({ json: {} });
  });
}

test("Themes entry renders both previews and evidence stays source-linked", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await expect(page.getByRole("heading", { name: "Themes", exact: true })).toBeVisible();
  await expect(page.locator("figure svg")).toHaveCount(2);
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
  await expect(page.locator(".cloud-plot svg")).toHaveCount(1);
  await expect(page.locator(".cloud-thumbnail svg")).toHaveCount(8);
  await expect(page.locator(".cloud-plot svg text").first()).toHaveText("tests");
  await page.getByRole("radio", { name: /schema · migration,.*weight/ }).click();
  await expect(page.locator(".stage-heading")).toContainText("schema · migration");
  await page.getByText("Inspect chart values", { exact: true }).click();
  await page.locator(".cloud-plot .values button").first().click();
  await expect(page.locator(".term-detail")).toContainText("Term weight");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: /^View all / }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("dialog").getByRole("link").first()).toHaveAttribute(
    "href",
    /#\/chat\/.*node=/,
  );
  await page.keyboard.press("Escape");
  await page.getByRole("radio", { name: "Over time", exact: true }).click();
  await expect(page.locator("figure svg")).toHaveCount(1);
  await page.getByRole("radio", { name: "Summary", exact: true }).click();
  await expect(page.locator("figure svg")).toHaveCount(1);
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByText("Use the same settings in Python", { exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toContainText('chart(kind="stacked_area"');
  await expect(page.getByRole("dialog")).toContainText("topic_count=8");
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    Reflect.get(window, "themeHistoryChanged")();
  });
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toHaveCount(0);
  await expect(
    page.getByText("History changed. Run your view again to see the current history."),
  ).toBeVisible();
});

test("word clouds measure terms after their web font loads", async ({ page }) => {
  await fixture(page);
  let releaseFonts = () => {};
  const fontsReleased = new Promise<void>((resolve) => {
    releaseFonts = resolve;
  });
  await page.route("**/*.woff2", async (route) => {
    await fontsReleased;
    await route.continue();
  });
  await page.addInitScript(() => {
    const measurements: boolean[] = [];
    Reflect.set(window, "cloudFontMeasurements", measurements);
    const measureText = CanvasRenderingContext2D.prototype.measureText;
    CanvasRenderingContext2D.prototype.measureText = function (text) {
      if (text === "tests" || text === "fixtures")
        measurements.push(document.fonts.check(this.font));
      return measureText.call(this, text);
    };
  });
  try {
    await page.goto("/#/insights?tab=themes", { waitUntil: "domcontentloaded" });
    await page.getByRole("button", { name: "See themes", exact: true }).click();
    await expect(page.locator(".cloud-plot figure")).toBeAttached();
    await page.evaluate(async () => {
      for (let frame = 0; frame < 3; frame++)
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    });
    expect(await page.evaluate(() => document.fonts.status)).toBe("loading");
  } finally {
    releaseFonts();
  }
  await expect(page.locator(".cloud-plot svg text").first()).toHaveText("tests");
  const measurements: boolean[] = await page.evaluate(() =>
    Reflect.get(window, "cloudFontMeasurements"),
  );
  expect(measurements.length).toBeGreaterThan(0);
  expect(measurements.every(Boolean)).toBe(true);
});

test("Themes resize between desktop and phone without browser errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  for (const width of [1440, 390, 1440, 390, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(page.locator(".cloud-plot svg text").first()).toHaveText("tests");
    await page.evaluate(async () => {
      for (let frame = 0; frame < 3; frame++)
        await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));
    });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  }
  expect(errors).toEqual([]);
});

test("phone selects one chat, clusters its turns, and reruns the exact evidence", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "Choose a chat", exact: true }).click();
  await page.getByRole("checkbox").first().click();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  const requested = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      requestedOptions(request.postDataJSON()).action === "clusters",
  );
  await page.getByRole("button", { name: "Find related turns", exact: true }).click();
  const options = requestedOptions((await requested).postDataJSON());
  expect(options.unit).toBe("turn");
  expect(options.selection.chats).toHaveLength(1);
  expect(options.selection.start).toBeUndefined();
  await expect(page.getByRole("heading", { name: "Turns that belong together" })).toBeVisible();
  await expect(page.locator("figure svg")).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
  await page.locator("button.group").first().click();
  const rerun = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      requestedOptions(request.postDataJSON()).action === "topics",
  );
  await page.getByRole("button", { name: "Find themes in these", exact: true }).click();
  const again = requestedOptions((await rerun).postDataJSON());
  expect(again.unit).toBe("turn");
  expect(again.selection.turns?.length).toBeGreaterThan(0);
  expect(again.selection.chats).toBeUndefined();
  expect(again.selection.turns?.every((ref) => ref.turn_id)).toBe(true);
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  await expect(page.locator(".cloud-plot svg")).toHaveCount(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
});

test("exploring one conversation clears a previous multi-chat selection", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await page.locator(".themes > button.scope").click();
  await page.getByText("Choose chats", { exact: true }).click();
  await page.getByRole("checkbox").nth(0).check();
  await page.getByRole("checkbox").nth(1).check();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await page.getByRole("button", { name: "Choose a chat", exact: true }).click();
  await expect(page.getByRole("checkbox", { checked: true })).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Use this selection", exact: true }),
  ).toBeDisabled();
  await page.getByRole("checkbox").first().check();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expect(page.locator(".themes > button.scope")).toContainText("One chat, by turn");
});

test("saved view opens by refreshing its definition and can be removed", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await page.getByRole("button", { name: "Save view", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Monthly work");
  await page.getByRole("dialog").getByRole("button", { name: "Save view", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  const saved = page.locator("article").filter({ hasText: "Monthly work" });
  await expect(saved).toContainText("Ready to refresh");
  const opened = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "get",
  );
  await saved.getByRole("button", { name: "Open", exact: true }).click();
  expect((await opened).postDataJSON()).toEqual({ action: "get", id: expect.any(String) });
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await saved.getByRole("button", { name: "Delete Monthly work" }).click();
  await page.getByRole("button", { name: "Delete view", exact: true }).click();
  await expect(saved).toHaveCount(0);
});

test("phone configures categories, reads cosine evidence and saves display names", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "Use my categories", exact: true }).click();
  await page.getByRole("button", { name: "Add category", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Search and indexing");
  await page.getByLabel("Description", { exact: true }).fill("Improving retrieval and index speed");
  await page
    .getByLabel("Examples, one per line")
    .fill("Reducing index refresh time\nImproving retrieval quality");
  await expect(page.getByLabel("Examples, one per line")).toHaveValue(
    "Reducing index refresh time\nImproving retrieval quality",
  );
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await page.getByRole("button", { name: "Match my categories", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Your categories", exact: true })).toBeVisible();
  await expect(page.locator(".stage-heading")).toContainText("matching chats");
  await expect(page.locator(".stage-heading")).not.toContainText("%");
  await page.getByRole("button", { name: /^View all / }).click();
  await expect(page.getByRole("dialog")).toContainText("Similarity 1.000");
  await page.getByLabel("Display name", { exact: true }).fill("Retrieval improvements");
  await page.getByRole("button", { name: "Rename", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(page.locator(".stage-heading")).toContainText("Retrieval improvements");
  const downloaded = page.waitForEvent("download");
  await page.getByRole("button", { name: "SVG", exact: true }).click();
  const exportPath = await (await downloaded).path();
  if (!exportPath) throw new Error("Missing SVG export");
  const svg = await readFile(exportPath, "utf8");
  expect(svg).toContain('id="mash-provenance"');
  expect(svg).toContain("Retrieval improvements");
  expect(svg).toContain("record_revision");
  await page.getByRole("button", { name: "Save view", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("My categories");
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("dialog").getByRole("button", { name: "Save view", exact: true }).click();
  const definition = (await saved).postDataJSON().definition;
  expect(definition.analysis.controls.categories[0].examples).toEqual([
    "Reducing index refresh time",
    "Improving retrieval quality",
  ]);
  expect(definition.analysis_presentation.labels[0].label).toBe("Retrieval improvements");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /My categories/ }).click();
  await expect(page.getByLabel("Examples, one per line")).toHaveValue(
    "Reducing index refresh time\nImproving retrieval quality",
  );
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test("qualification keeps excluded evidence and a source-safe comparison", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const longTitle =
    "Review the indexing performance and the remaining work before the next release. ".repeat(12);
  await fixture(page, longTitle);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  const supportingTitle = page.locator(".supporting a span").first();
  await expect(supportingTitle).toHaveText(longTitle.trim());
  expect(
    await supportingTitle.evaluate(
      (node) =>
        node.getBoundingClientRect().height <=
        Number.parseFloat(getComputedStyle(node).lineHeight) * 3 + 1,
    ),
  ).toBe(true);
  await expect(page.locator(".supporting a").first()).toHaveAttribute("href", /#\/chat\//);
  expect(
    await page
      .locator(".supporting a svg")
      .first()
      .evaluate((node) => node.getBoundingClientRect().width),
  ).toBeGreaterThanOrEqual(14);
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /What counts as a theme/ }).click();
  await page.getByLabel("Minimum chats", { exact: true }).fill("10000");
  await page.getByLabel("Minimum association", { exact: true }).fill("0.2");
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await expect(page.getByRole("heading", { name: "No themes meet these settings" })).toBeVisible();
  await page.getByRole("switch", { name: "Show excluded themes" }).check();
  await expect(page.locator(".cloud-thumbnail svg")).toHaveCount(8);
  await expect(page.locator(".stage-heading")).toContainText("below qualification threshold");
  await page.getByRole("button", { name: /^View all / }).click();
  await expect(page.getByRole("dialog")).toContainText("Below the minimum for chats");
  await page.getByRole("switch", { name: "Include weaker associations" }).check();
  await expect(page.getByRole("dialog").getByRole("link").first()).toHaveAttribute(
    "href",
    /#\/chat\/.*node=/,
  );
  await page.keyboard.press("Escape");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.getByRole("button", { name: "Details and comparison", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("Both use the same source revisions");
  await expect(page.getByRole("dialog")).toContainText("min_chats");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.keyboard.press("Escape");
  await page.evaluate(() => Reflect.get(window, "themeHistoryChanged")());
  await expect(
    page.getByRole("button", { name: "Details and comparison", exact: true }),
  ).toHaveCount(0);
  await page.unrouteAll({ behavior: "wait" });
});

test("word colors update locally, survive saves and appear in SVG exports", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  let fits = 0;
  page.on("request", (request) => {
    if (
      request.url().includes("/api/insights/analysis") &&
      request.postDataJSON()?.request?.action === "topics"
    )
      fits += 1;
  });
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await expect(page.locator(".cloud-plot svg text").first()).toHaveText("tests");
  const fitted = fits;
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /^Display/ }).click();
  await page.getByRole("radio", { name: "Multicolor", exact: true }).click();
  await page.getByRole("button", { name: "Add word color", exact: true }).click();
  await page.getByLabel("Word 1", { exact: true }).fill("tests");
  await page.getByLabel("Hex color 1", { exact: true }).fill("#ABC123");
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator(".cloud-plot svg text").filter({ hasText: /^tests$/ })).toHaveAttribute(
    "fill",
    "#ABC123",
  );
  expect(fits).toBe(fitted);
  expect(
    await page
      .locator(".cloud-plot svg text")
      .evaluateAll((words) => new Set(words.map((word) => word.getAttribute("fill"))).size),
  ).toBeGreaterThan(2);
  const downloaded = page.waitForEvent("download");
  await page.getByRole("button", { name: "SVG", exact: true }).click();
  const path = await (await downloaded).path();
  if (!path) throw new Error("Missing SVG export");
  const svg = await readFile(path, "utf8");
  expect(svg).toContain('fill="#ABC123"');
  expect(svg).toContain("wordcloud_color_mode");
  await page.getByRole("button", { name: "Save view", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Colorful themes");
  await page.getByRole("dialog").getByRole("button", { name: "Save view", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await page
    .locator(".saved-grid article")
    .filter({ hasText: "Colorful themes" })
    .getByRole("button", { name: "Open", exact: true })
    .click();
  await expect(page.locator(".cloud-plot svg text").filter({ hasText: /^tests$/ })).toHaveAttribute(
    "fill",
    "#ABC123",
  );
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /^Display/ }).click();
  await expect(page.getByLabel("Hex color 1", { exact: true })).toHaveValue("#ABC123");
  await page.getByRole("radio", { name: "Single color", exact: true }).click();
  await page.getByRole("button", { name: "Remove word color 1", exact: true }).click();
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await expect(page.locator(".cloud-plot svg text").first()).not.toHaveAttribute("fill", "#ABC123");
  expect(fits).toBe(fitted);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.unrouteAll({ behavior: "wait" });
});
