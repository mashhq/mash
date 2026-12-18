import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("phone keeps selected topic map and evidence within the viewport", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await openStoredTopics(page, "timeline");
  await expect(page.getByText(/selected turns processed/)).toBeVisible();
  await page.locator("section > div.grid > button").first().click();
  await expect(page.getByRole("heading", { name: "Chats in this topic" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(
    true,
  );
});
