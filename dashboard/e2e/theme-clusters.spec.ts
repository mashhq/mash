import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("browser map selects the same stored evidence as the hierarchy list", async ({ page }) => {
  await fixture(page);
  await openStoredTopics(page);
  const map = page.getByRole("region", { name: "Topic map" });
  await expect(map.getByRole("button").first()).toBeVisible();
  const label = (await map.getByRole("button").first().textContent()) ?? "";
  await map.getByRole("button").first().click();
  await expect(page.getByRole("heading", { name: label, exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Chats in this topic" })).toBeVisible();
});
