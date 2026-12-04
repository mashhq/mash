import { expect, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

test("phone saves runtime cleanup and shows selected examples while preserving all members", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page, "", true);
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /What to read/ }).click();
  const cleanup = page.getByRole("switch", { name: "Remove runtime notices", exact: true });
  await expect(cleanup).not.toBeChecked();
  await cleanup.check();
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await expect(page.getByText(/4 runtime notices removed/)).toBeVisible();
  const run = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/analysis") &&
      request.postDataJSON().request.action === "topics",
  );
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  expect((await run).postDataJSON().request.controls.exclude_runtime_notices).toBe(true);
  await expect(page.locator(".supporting a")).toHaveCount(1);
  await expect(page.locator(".supporting a")).toHaveText("Selected representative");
  await expect(page.locator(".supporting a")).toHaveAttribute("href", /#\/chat\/.*node=/);
  await page.getByRole("button", { name: /^View all / }).click();
  await expect(page.getByRole("dialog").getByRole("link").first()).toContainText(
    "Highest mixture member",
  );
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(
    page.locator("dl > div").filter({ hasText: "Runtime notices removed" }),
  ).toContainText("4");
  await expect(page.getByRole("dialog")).toContainText("exclude_runtime_notices=True");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Save view", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Cleaned dialogue");
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("dialog").getByRole("button", { name: "Save view", exact: true }).click();
  expect((await saved).postDataJSON().definition.analysis.controls.exclude_runtime_notices).toBe(
    true,
  );
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await page
    .locator("article")
    .filter({ hasText: "Cleaned dialogue" })
    .getByRole("button", { name: "Open", exact: true })
    .click();
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /What to read/ }).click();
  await expect(cleanup).toBeChecked();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
});
