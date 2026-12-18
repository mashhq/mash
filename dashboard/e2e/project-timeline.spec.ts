import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("topic timeline counts selected stored turns with source evidence", async ({ page }) => {
  await fixture(page);
  await openStoredTopics(page, "timeline");
  await expect(page.getByRole("heading", { name: "Topics over time" })).toBeVisible();
  await page.locator("section > div.grid > button").first().click();
  await expect(page.getByRole("heading", { name: "Selected topic by day" })).toBeVisible();
  await expect(page.getByRole("table").getByRole("row").nth(1)).toBeVisible();
  await expect(page.getByRole("heading", { name: "Chats in this topic" })).toBeVisible();
});
