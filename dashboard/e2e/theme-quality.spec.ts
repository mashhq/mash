import { expect, type Page, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

async function expectQualification(page: Page, counts: readonly number[]) {
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /What counts as a theme/ }).click();
  for (const [index, label] of [
    "Minimum chats",
    "Minimum active days",
    "Minimum projects",
    "Minimum association",
  ].entries())
    await expect(page.getByLabel(label, { exact: true })).toHaveValue(String(counts[index]));
}

test("new qualifications follow scope until customized and small cohorts retain the topic cap", async ({
  page,
}) => {
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await expectQualification(page, [3, 2, 1, 0.2]);
  await expect(page.getByRole("dialog")).toContainText("at least 20%");
  await page.getByRole("button", { name: "Close settings", exact: true }).click();
  await page.getByRole("button", { name: "Choose a chat", exact: true }).click();
  await page.getByRole("checkbox").first().check();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expectQualification(page, [1, 0, 0, 0.2]);
  await page.getByRole("button", { name: "Close settings", exact: true }).click();
  await page.locator(".themes > button.scope").click();
  await page.getByRole("radio", { name: "All chats", exact: true }).click();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expectQualification(page, [3, 2, 1, 0.2]);
  await page.getByRole("button", { name: "Close settings", exact: true }).click();
  await page.locator(".themes > button.scope").click();
  await page.getByRole("radio", { name: "Choose chats", exact: true }).click();
  await page.getByRole("checkbox").nth(0).check();
  await page.getByRole("checkbox").nth(1).check();
  await page.getByRole("combobox", { name: "Analysis unit", exact: true }).click();
  await page.getByRole("option", { name: "Whole chats", exact: true }).click();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expectQualification(page, [2, 2, 1, 0.2]);
  await page.getByRole("button", { name: "Close settings", exact: true }).click();
  const run = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/analysis") &&
      request.postDataJSON().request.action === "topics",
  );
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  expect((await run).postDataJSON().request.topic_count).toBe(2);
  await expectQualification(page, [2, 2, 1, 0.2]);
  await page.getByLabel("Minimum chats", { exact: true }).fill("4");
  await page.getByLabel("Minimum association", { exact: true }).fill("0.35");
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await page.getByRole("button", { name: "Choose a chat", exact: true }).click();
  await page.getByRole("checkbox").first().check();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expectQualification(page, [4, 2, 1, 0.35]);
});

test("older saved definitions keep omitted qualification defaults when opened and scoped", async ({
  page,
}) => {
  await fixture(page, "", false, true);
  await page.goto("/#/insights?tab=themes");
  await page
    .locator("article")
    .filter({ hasText: "Older saved view" })
    .getByRole("button", { name: "Open", exact: true })
    .click();
  await expectQualification(page, [1, 0, 0, 0]);
  await page.getByRole("button", { name: "Close settings", exact: true }).click();
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await page.getByRole("button", { name: "Choose a chat", exact: true }).click();
  await page.getByRole("checkbox").first().check();
  await page.getByRole("button", { name: "Use this selection", exact: true }).click();
  await expectQualification(page, [1, 0, 0, 0]);
});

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
