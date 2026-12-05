import { expect, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

test("project timeline selects evidence, zooms, saves labels and clears changed history", async ({
  page,
}) => {
  await fixture(page);
  await page.goto("/#/insights?tab=timeline");
  const firstRequest = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      request.postDataJSON()?.request?.action === "topics",
  );
  await page.getByRole("button", { name: "Build timeline", exact: true }).click();
  expect((await firstRequest).postDataJSON().request.limits.max_response_bytes).toBe(8_000_000);
  await expect(page.getByRole("heading", { name: "Project timeline", exact: true })).toBeVisible();
  const details = page.locator("aside").getByRole("region", { name: "Selection details" });
  await expect(details.getByRole("link").first()).toHaveAttribute("href", /#\/chat\/.*message=/);
  await page.getByRole("radio", { name: "Two weeks", exact: true }).click();
  await expect(page.getByRole("button", { name: "Next week", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Next week", exact: true }).click();
  await expect(page.getByRole("button", { name: "Previous week", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Reset", exact: true }).click();
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /What counts as a phase/ }).click();
  await page.getByLabel("Minimum activity share", { exact: true }).fill("0.02");
  await page.getByLabel("Minimum supporting turns per period", { exact: true }).fill("2");
  const changedRequest = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      request.postDataJSON()?.request?.action === "topics",
  );
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  expect((await changedRequest).postDataJSON()).toMatchObject({
    request: { timeline: { interval: "day", min_share: 0.02, min_units: 2 } },
  });
  await details.getByRole("button", { name: "Edit label" }).click();
  await details.getByLabel("Phase label").fill("Architecture exploration");
  await details.getByRole("button", { name: "Apply label" }).click();
  await expect(details.getByRole("heading", { name: "Architecture exploration" })).toBeVisible();
  await page.getByRole("button", { name: "Save view", exact: true }).click();
  await page.getByRole("dialog").getByLabel("Name", { exact: true }).fill("Project phases");
  await page.getByRole("dialog").getByRole("button", { name: "Save view", exact: true }).click();
  await expect(page.getByText(/Saved “Project phases”/)).toBeVisible();
  await page.getByRole("button", { name: "New timeline" }).click();
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(details.getByRole("heading", { name: "Architecture exploration" })).toBeVisible();
  await page.evaluate(() => Reflect.get(window, "themeHistoryChanged")());
  await expect(page.getByRole("region", { name: "Selection details" })).toHaveCount(0);
  await expect(
    page.getByText("History changed. Run your view again to see the current history."),
  ).toBeVisible();
  await page.getByRole("link", { name: "Themes", exact: true }).click();
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await page.getByRole("button", { name: "New timeline", exact: true }).click();
  const clusterRequest = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      request.postDataJSON()?.request?.action === "clusters",
  );
  await page.getByRole("button", { name: "Find related turns", exact: true }).click();
  expect((await clusterRequest).postDataJSON().request.timeline).toBeNull();
  await expect(page.getByRole("heading", { name: "Turns that belong together" })).toBeVisible();
  await page.unrouteAll({ behavior: "wait" });
});

test("timeline saved views exclude ordinary theme reports", async ({ page }) => {
  await fixture(page, "", false, true);
  await page.goto("/#/insights?tab=timeline");
  await expect(page.getByRole("heading", { name: "Project timeline", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Older saved view", exact: true })).toHaveCount(0);
  await page.getByRole("link", { name: "Themes", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Older saved view", exact: true })).toBeVisible();
  await page.unrouteAll({ behavior: "wait" });
});

test("phone places evidence immediately after the selected phase", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights?tab=timeline");
  await page.getByRole("button", { name: "Build timeline", exact: true }).click();
  const story = page.locator(".mobile-story");
  await expect(story.getByRole("radio").first()).toBeInViewport();
  const phase = story.getByRole("radio").nth(2);
  await phase.click();
  await expect(story.getByRole("region", { name: "Selection details" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
  await expect(story.getByRole("link").first()).toHaveAttribute("href", /#\/chat\//);
});
