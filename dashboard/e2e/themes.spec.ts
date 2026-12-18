import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("stored themes show real linked evidence and clear after history changes", async ({
  page,
}) => {
  await fixture(page);
  const fits: string[] = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/insights/analysis")) fits.push(r.postData() ?? "");
  });
  await openStoredTopics(page);
  await expect(page.getByText(/selected turns processed/)).toBeVisible();
  await page.locator("section > div.grid > button").first().click();
  await expect(page.getByRole("heading", { name: "Chats in this topic" })).toBeVisible();
  await expect(page.locator("a[href*='#/chat/']").first()).toHaveAttribute("href", /node=/);
  expect(fits).toEqual([]);
  const scoped = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/topics") &&
      request.postDataJSON()?.selection?.chats?.length === 1,
  );
  await page
    .getByRole("button", { name: /^Only this chat/ })
    .first()
    .click();
  const reference = (await scoped).postDataJSON().selection.chats[0];
  expect(reference.source_id).toMatch(/^demo-/);
  expect(reference.chat_id).toBeTruthy();
  await expect(page.getByText(/1 of 1 selected turns processed/)).toBeVisible();
  await page.evaluate(() => {
    const changed: unknown = Reflect.get(window, "themeHistoryChanged");
    if (typeof changed !== "function") throw new Error("History event fixture missing");
    changed();
  });
  await expect(
    page.getByText("History changed. Read topics again to see the current selection."),
  ).toBeVisible();
  await expect(page.getByText(/selected turns processed/)).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Topic map" })).toHaveCount(0);
  await page.getByRole("button", { name: "Read topics", exact: true }).click();
  await expect(page.getByText(/selected turns processed/)).toBeVisible();
});
