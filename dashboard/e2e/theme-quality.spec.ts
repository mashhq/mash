import { expect, type Page } from "@playwright/test";
import { test } from "./routes";
import { fixture } from "./themes.fixture";

async function chooseSemanticMethod(page: Page) {
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /^Method / }).click();
  await page.getByRole("combobox", { name: "Topic model", exact: true }).click();
  await page.getByRole("option", { name: "BERTopic · semantic groups", exact: true }).click();
}

test("phone uses automatic semantic themes and saves assignment counts", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights?tab=themes");
  await chooseSemanticMethod(page);
  await expect(page.getByRole("radio", { name: "Automatic", exact: true })).toBeChecked();
  await page.getByRole("combobox", { name: "Topic model", exact: true }).click();
  await page.getByRole("option", { name: "NMF · weighted words", exact: true }).click();
  await expect(page.getByLabel("Number of themes", { exact: true })).toHaveValue("8");
  await page.getByRole("combobox", { name: "Topic model", exact: true }).click();
  await page.getByRole("option", { name: "BERTopic · semantic groups", exact: true }).click();
  await page.getByRole("radio", { name: "Fixed count", exact: true }).click();
  await page.getByRole("spinbutton", { name: "Number of themes", exact: true }).fill("3");
  await page.getByRole("radio", { name: "Automatic", exact: true }).click();
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  const analysis = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/analysis") &&
      request.postDataJSON().request.action === "topics",
  );
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  expect((await analysis).postDataJSON().request).toMatchObject({
    topic_count: "auto",
    controls: { topic_algorithm: "bertopic" },
  });
  await expect(page.locator(".stage-heading")).toContainText(/assigned chats/);
  await page.getByRole("button", { name: /^\d+ unassigned$/ }).click();
  await expect(page.getByRole("dialog")).toContainText("Unassigned");
  await expect(page.getByRole("dialog").getByRole("link").first()).toHaveAttribute(
    "href",
    /#\/chat\/.*node=/,
  );
  await page.getByRole("button", { name: "Close supporting chats" }).click();
  await page.getByRole("button", { name: /^View all / }).click();
  await expect(page.getByRole("dialog")).toContainText("Assigned");
  await expect(page.getByRole("switch", { name: "Include weaker associations" })).toHaveCount(0);
  await expect(page.getByRole("dialog")).not.toContainText("100%");
  await page.getByRole("button", { name: "Close supporting chats" }).click();
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText('topic_count="auto"');
  await expect(page.getByRole("dialog")).toContainText('y="matched_units"');
  await expect(page.getByRole("dialog")).toContainText("insights.LocalEmbeddings");
  await page.getByRole("button", { name: "Close analysis details" }).click();
  await page.getByRole("button", { name: "Save chart", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Semantic work");
  await page.getByRole("dialog").getByRole("button", { name: "Save chart", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  await page
    .locator("article")
    .filter({ hasText: "Semantic work" })
    .getByRole("button", { name: "Open", exact: true })
    .click();
  await page.getByRole("button", { name: "Refine", exact: true }).click();
  await page.getByRole("button", { name: /^Method / }).click();
  await expect(page.getByRole("combobox", { name: "Topic model", exact: true })).toHaveText(
    "BERTopic",
  );
  await expect(page.getByRole("radio", { name: "Automatic", exact: true })).toBeChecked();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test("semantic failures stay actionable and an empty grouping keeps unassigned evidence", async ({
  page,
}) => {
  await fixture(page);
  let failure = "BERTopic requires the optional mash-insights[bertopic] package.";
  await page.route("**/api/insights/analysis", async (route) => {
    const request = route.request().postDataJSON();
    if (request.request.action !== "topics") return route.fallback();
    if (failure) return route.fulfill({ status: 400, json: { error: { message: failure } } });
    const result = await page.evaluate(async (options) => {
      const path = "/src/demo/themes.ts";
      const fixture = await import(/* @vite-ignore */ path);
      const result = fixture.themeFixture(options, Date.now());
      return {
        ...result,
        topics: [],
        topic_weights: {},
        unclassified: result.units,
        charts: {},
        coverage: { ...result.coverage, unclassified_units: result.units.length },
      };
    }, request.request);
    return route.fulfill({ json: result });
  });
  await page.goto("/#/insights?tab=themes");
  await chooseSemanticMethod(page);
  await page.getByRole("button", { name: "Apply settings", exact: true }).click();
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("optional mash-insights[bertopic]");
  failure =
    "Automatic BERTopic needs at least 5 usable chats or turns. Choose a fixed theme count.";
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Choose a fixed theme count");
  failure = "";
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  await expect(page.getByRole("heading", { name: "No themes found", exact: true })).toBeVisible();
  await page.getByRole("button", { name: /^\d+ unassigned$/ }).click();
  await expect(page.getByRole("dialog").getByRole("link")).toHaveCount(23);
});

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
  await page.getByRole("button", { name: "Save chart", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Cleaned dialogue");
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("dialog").getByRole("button", { name: "Save chart", exact: true }).click();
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
