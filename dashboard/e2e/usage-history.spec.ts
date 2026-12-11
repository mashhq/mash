import { expect } from "@playwright/test";
import type { BuilderRequest } from "../src/lib/insightBuilder";
import type { InsightResult } from "../src/lib/insights";
import { test } from "./routes";
import { fixture, mainReads, ready } from "./usage.fixture";

test("builder results from a different revision cannot supply supporting charts or evidence", async ({
  page,
}) => {
  await fixture(page);
  await page.route("**/api/insights/builder/query", async (route) => {
    const body: { request: BuilderRequest } = route.request().postDataJSON();
    if (!body.request.evidence && body.request.measures[0]?.name !== "sessions")
      return route.fallback();
    const result: InsightResult = await page.evaluate(async (request) => {
      const fixturePath = "/src/demo/usage.ts";
      const { usageDemo } = await import(/* @vite-ignore */ fixturePath);
      return usageDemo(request, Date.now());
    }, body.request);
    await route.fulfill({
      json: {
        version: 1,
        result: {
          ...result,
          provenance: { ...result.provenance, source_revision: "newer-history" },
        },
        timing_ms: { queue: 0, database: 0, total: 0 },
        advice: [],
      },
    });
  });
  await page.goto("/#/insights?tab=usage");
  await expect(
    page
      .getByRole("region", { name: "Prompts over time", exact: true })
      .getByRole("img", { name: "Prompts over time" }),
  ).toBeVisible();
  await expect(
    page.getByText(
      "History changed while these charts loaded. Refresh to bring the remaining results up to date.",
      { exact: true },
    ),
  ).toBeVisible();
  await expect(
    page
      .getByRole("region", { name: "Session spans", exact: true })
      .getByRole("img", { name: "Session spans" }),
  ).toHaveCount(0);
  const evidenceRead = page.waitForResponse(
    (response) =>
      response.url().endsWith("/api/insights/builder/query") &&
      Boolean(response.request().postDataJSON().request.evidence),
  );
  await page.getByRole("button", { name: "Show conversations", exact: true }).click();
  await evidenceRead;
  await expect(page.getByText("Reading conversations…", { exact: true })).toHaveCount(0);
  await expect(
    page.getByRole("region", { name: "Matching conversations", exact: true }).getByRole("link"),
  ).toHaveCount(0);
});

test("history changes clear charts and evidence until an explicit refresh", async ({ page }) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.getByRole("button", { name: "Show conversations", exact: true }).click();
  const evidence = page.getByRole("region", { name: "Matching conversations", exact: true });
  await expect(evidence.getByRole("link").first()).toBeVisible();
  const count = mainReads(reads).length;
  await page.evaluate(() => Reflect.get(window, "usageHistoryChanged")());
  await expect(
    page.getByText("History changed. Refresh to see the current results.", { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole("region", { name: "Prompts over time", exact: true })).toHaveCount(0);
  await expect(evidence.getByRole("link")).toHaveCount(0);
  expect(mainReads(reads)).toHaveLength(count);
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await ready(page);
  await expect(evidence.getByRole("link").first()).toBeVisible();
  expect(mainReads(reads)).toHaveLength(count + 1);
});

test("returning after a history change rereads inactive charts and conversation evidence", async ({
  page,
}) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.getByRole("button", { name: "Show conversations", exact: true }).click();
  const evidence = page.getByRole("region", { name: "Matching conversations", exact: true });
  await expect(evidence.getByRole("link").first()).toBeVisible();
  const prompts = mainReads(reads).length;
  const sessions = mainReads(reads, "sessions").length;
  const evidenceReads = () =>
    reads.filter((read) => read.request.evidence?.measures.includes("prompts"));
  const conversations = evidenceReads().length;
  const navigation = page.getByRole("button", { name: "Open navigation", exact: true });
  if (await navigation.isVisible()) await navigation.click();
  await page
    .getByRole("navigation", { name: "Main", exact: true })
    .getByRole("link", { name: "Chats", exact: true })
    .click();
  await expect(page.getByRole("region", { name: "Agent usage", exact: true })).toHaveCount(0);
  await page.evaluate(() => Reflect.get(window, "usageHistoryChanged")());
  expect(mainReads(reads)).toHaveLength(prompts);
  await page.evaluate(() => {
    location.hash = "/insights?tab=usage";
  });
  await ready(page);
  await expect.poll(() => mainReads(reads).length).toBe(prompts + 1);
  await expect.poll(() => mainReads(reads, "sessions").length).toBe(sessions + 1);
  await page.getByRole("button", { name: "Show conversations", exact: true }).click();
  await expect.poll(() => evidenceReads().length).toBe(conversations + 1);
  await expect(evidence.getByRole("link").first()).toBeVisible();
});

test("catalog refresh preserves unfinished date and agent filters", async ({ page }) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.getByRole("button", { name: "Filters", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Filter usage" });
  await dialog.getByLabel("From", { exact: true }).fill("2026-11-01");
  await dialog.getByLabel("Through", { exact: true }).fill("2026-11-30");
  await dialog.getByRole("combobox", { name: "Usage agent" }).click();
  await page.getByRole("option", { name: "Codex", exact: true }).click();
  await page.route(
    (url) => url.pathname === "/api/chats",
    async (route) => {
      const body = await page.evaluate(async () => {
        const fixturePath = "/src/demo/backend.ts";
        const { respond } = await import(/* @vite-ignore */ fixturePath);
        const answer = respond(`${location.origin}/api/chats`, "GET", Date.now());
        answer.body.chats[0].project = "/home/sam/code/refreshed-project";
        return answer.body;
      });
      await route.fulfill({ json: body });
    },
  );
  const refreshed = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/api/chats",
  );
  await page.evaluate(() => Reflect.get(window, "usageHistoryChanged")());
  await refreshed;
  await dialog.getByRole("combobox", { name: "Usage project" }).click();
  await expect(
    page.getByRole("option", { name: "/home/sam/code/refreshed-project" }),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog.getByLabel("From", { exact: true })).toHaveValue("2026-11-01");
  await expect(dialog.getByLabel("Through", { exact: true })).toHaveValue("2026-11-30");
  await expect(dialog.getByRole("combobox", { name: "Usage agent" })).toHaveText("Codex");
  await page.getByRole("button", { name: "Apply filters", exact: true }).click();
  await expect
    .poll(() => mainReads(reads).at(-1)?.request.selection)
    .toEqual({
      start: Date.parse("2026-11-01T00:00:00Z"),
      end: Date.parse("2026-12-01T00:00:00Z"),
      agents: ["codex"],
    });
});
