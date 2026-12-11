import { expect, type Page } from "@playwright/test";
import type { BuilderRequest } from "../src/lib/insightBuilder";
import type { InsightResult } from "../src/lib/insights";
import type { UsageQuestion } from "../src/lib/usageQueries";
import { endRouting, test } from "./routes";
import { fixture, mainReads, matchesQuestion, type Read, ready } from "./usage.fixture";

async function question(page: Page, label: string): Promise<void> {
  await page.getByRole("combobox", { name: "Usage question" }).click();
  await page.getByRole("option", { name: label, exact: true }).click();
}

async function assertTotals(page: Page, reads: readonly Read[]): Promise<void> {
  const latest = mainReads(reads).at(-1);
  expect(latest).toBeDefined();
  const total = latest?.result.rows.reduce((sum, row) => sum + Number(row[3]), 0) ?? 0;
  await expect(page.getByLabel("Usage totals").locator("dd").first()).toHaveText(
    total.toLocaleString(),
  );
}

async function holdNext(page: Page, question: UsageQuestion) {
  let arrived = () => {};
  let release = () => {};
  const started = new Promise<void>((resolve) => {
    arrived = resolve;
  });
  const finished = new Promise<void>((resolve) => {
    release = resolve;
  });
  let held = false;
  await page.route("**/api/insights/builder/query", async (route) => {
    const body: { request: BuilderRequest } = route.request().postDataJSON();
    if (!held && matchesQuestion(body.request, question)) {
      held = true;
      arrived();
      await finished;
    }
    await route.fallback();
  });
  return { started, release };
}

test("agent, machine and date selections keep charts and conversation evidence linked", async ({
  page,
}, testInfo) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.screenshot({ path: testInfo.outputPath("desktop-fixture.png"), fullPage: true });
  await assertTotals(page, reads);
  const initialTotal = await page.getByLabel("Usage totals").locator("dd").first().textContent();
  const agent = page.getByRole("region", { name: "By agent", exact: true });
  await agent.getByText("Inspect chart values", { exact: true }).click();
  const codex = agent.getByRole("button", { name: /^Codex, codex,/ });
  await codex.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Clear agent filter" })).toBeVisible();
  await expect.poll(() => mainReads(reads).at(-1)?.request.selection?.agents).toEqual(["codex"]);
  await ready(page);
  await assertTotals(page, reads);
  const machines = page.getByRole("region", { name: "Agents by machine", exact: true });
  await machines.getByText("Inspect chart values", { exact: true }).click();
  const cell = machines.getByRole("button").first();
  const machine = (await cell.getAttribute("aria-label"))?.split(", ")[0];
  expect(machine).toBeTruthy();
  await cell.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => mainReads(reads).at(-1)?.request.nodes).toEqual([machine]);
  await ready(page);
  await assertTotals(page, reads);
  await page.getByRole("button", { name: "Show conversations", exact: true }).click();
  const evidence = page.getByRole("region", { name: "Matching conversations", exact: true });
  await expect(evidence.getByRole("link").first()).toBeVisible();
  const evidenceRead = reads.findLast((read) =>
    read.request.evidence?.measures.includes("prompts"),
  );
  expect(evidenceRead?.request.selection).toEqual(mainReads(reads).at(-1)?.request.selection);
  expect(evidenceRead?.request.nodes).toEqual([machine]);
  for (const row of evidenceRead?.result.rows ?? []) {
    const title = String(row[3]);
    const link = evidence.getByRole("link").filter({ hasText: title });
    await expect(link).toHaveAttribute(
      "href",
      `#/chat/${row[1]}?node=${encodeURIComponent(String(row[2]))}&message=`,
    );
    expect(row[0]).toBe(`demo-${row[2]}`);
  }
  await page.getByRole("button", { name: "Clear agent filter" }).click();
  await expect(page.getByRole("button", { name: "Clear agent filter" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Clear machine filter" })).toBeVisible();
  await page.getByRole("button", { name: "Reset filters", exact: true }).click();
  await ready(page);
  await page.getByRole("button", { name: "Filters", exact: true }).click();
  await page.getByRole("dialog").getByLabel("From", { exact: true }).fill("2000-01-01");
  await page.getByRole("dialog").getByLabel("Through", { exact: true }).fill("2000-01-02");
  await page.getByRole("button", { name: "Apply filters", exact: true }).click();
  await expect(page.getByText("No prompts in this selection.", { exact: true })).toBeVisible();
  await expect(
    page.getByText("No matching conversations in this selection.", { exact: true }),
  ).toBeVisible();
  await assertTotals(page, reads);
  await page.getByRole("radio", { name: "Last 30 days", exact: true }).click();
  await ready(page);
  await expect(page.getByLabel("Usage totals").locator("dd").first()).toHaveText(
    initialTotal ?? "",
  );
  await page.getByText("Data and query", { exact: true }).click();
  await expect(page.getByRole("columnheader", { name: "prompts", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Selection", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "SQL", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Parameters", exact: true })).toBeVisible();
  const first = mainReads(reads)[0];
  await expect(page.getByRole("table").locator("tbody tr")).toHaveCount(
    first?.result.rows.length ?? 0,
  );
  const conversation = evidence.getByRole("link").first();
  const address = await conversation.getAttribute("href");
  const expectedNode = new URLSearchParams(address?.split("?")[1]).get("node");
  const transcript = page.waitForRequest(
    (request) => new URL(request.url()).pathname === "/api/chat",
  );
  await conversation.click();
  const opened = new URL((await transcript).url());
  expect(opened.searchParams.get("node")).toBe(expectedNode);
});

test("days are counted in the home time zone, which the period names", async ({ page }) => {
  const reads = await fixture(page);
  // Five and a half hours ahead of UTC: a day begins at 18:30 UTC the day before.
  await page.route("**/api/insights/time-zone*", (route) =>
    route.fulfill({ json: { time_zone: "Asia/Kolkata", source: "configured" } }),
  );
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await expect(page.getByLabel("Current usage filters")).toContainText("· Asia/Kolkata time");
  const request = mainReads(reads).at(-1)?.request;
  expect(request?.group_by?.[0]).toMatchObject({ bucket: "day", timezone: "Asia/Kolkata" });
  const { start, end } = request?.selection ?? {};
  expect(new Date(start ?? 0).toISOString()).toMatch(/T18:30:00\.000Z$/);
  expect(new Date(end ?? 0).toISOString()).toMatch(/T18:30:00\.000Z$/);
  expect((end ?? 0) - (start ?? 0)).toBe(30 * 86_400_000);
  expect(mainReads(reads, "sessions").at(-1)?.request.selection).toEqual(request?.selection);
  await page.getByRole("button", { name: "Filters", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("Dates are in Asia/Kolkata time");
});

test("all six questions preserve selected filters and draw their recorded measures", async ({
  page,
}) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.getByRole("radio", { name: "Last 7 days", exact: true }).click();
  await ready(page);
  const selection = mainReads(reads).at(-1)?.request.selection;
  const views = [
    ["Models", "models", "Assistant messages by model"],
    ["Response length", "responses", "Average response length"],
    ["Turn duration", "turns", "Recorded turn spans"],
    ["Sessions", "sessions", "Session spans"],
    ["Slow tools", "tools", "Tool durations"],
    ["Prompting", "usage", "Prompts over time"],
  ] as const;
  for (const [label, id, title] of views) {
    await question(page, label);
    await expect(
      page.getByRole("region", { name: title, exact: true }).getByRole("img", { name: title }),
    ).toBeVisible();
    expect(mainReads(reads, id).at(-1)?.request.selection).toEqual(selection);
  }
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a brush submits once at gesture completion and keeps keyboard date selection available", async ({
  page,
}) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  const count = mainReads(reads).length;
  const chart = page.getByRole("region", { name: "Prompts over time", exact: true });
  // LayerChart attaches the brush just after it draws the bars.
  await expect(chart.locator(".lc-brush-context")).toBeAttached();
  const bounds = await chart.getByRole("img", { name: "Prompts over time" }).boundingBox();
  if (!bounds) throw new Error("The daily chart must have a rendered bounding box.");
  const y = bounds.y + bounds.height * 0.4;
  await page.mouse.move(bounds.x + bounds.width * 0.3, y);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width * 0.65, y, { steps: 12 });
  expect(mainReads(reads)).toHaveLength(count);
  await page.mouse.up();
  await expect.poll(() => mainReads(reads).length).toBe(count + 1);
  await ready(page);
  expect(mainReads(reads)).toHaveLength(count + 1);
  await chart.getByText("Inspect chart values", { exact: true }).click();
  const day = chart.getByRole("button").first();
  const date = (await day.getAttribute("aria-label"))?.split(", ")[0];
  await day.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByLabel("Current usage filters")).toContainText(`${date} – ${date}`);
  await expect.poll(() => mainReads(reads).length).toBe(count + 2);
  await assertTotals(page, reads);
  // The selection also rereads session spans; let that read finish.
  await endRouting(page);
});

test("missing models, durations and coverage stay explicit", async ({ page }) => {
  await fixture(page, true);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await expect(
    page.getByText(/Some machines have incomplete or unknown indexed history/),
  ).toBeVisible();
  await expect(
    page.getByText("14 messages have no date and are excluded from this period.", { exact: true }),
  ).toBeVisible();
  await question(page, "Models");
  await expect(page.getByText("7 messages have no recorded model.", { exact: true })).toBeVisible();
  await expect(
    page
      .getByRole("region", { name: "Assistant messages by model", exact: true })
      .getByRole("img", { name: "Assistant messages by model" }),
  ).toContainText("Unknown model");
  await question(page, "Turn duration");
  const turns = page.getByRole("region", { name: "Recorded turn spans", exact: true });
  await expect(turns.getByText(/0 of 3 turns have a recorded span/)).toBeVisible();
  await turns.getByText("1 group has no measured duration", { exact: true }).click();
  await expect(turns.getByText("Codex", { exact: true })).toBeVisible();
  await expect(turns.locator("svg")).toHaveCount(0);
  await question(page, "Slow tools");
  const tools = page.getByRole("region", { name: "Tool durations", exact: true });
  await expect(
    tools.getByText("0 of 4 calls have measured durations.", { exact: true }),
  ).toBeVisible();
  await tools.getByText("1 group has no measured duration", { exact: true }).click();
  await expect(tools.getByText("Shell · Atlas", { exact: true })).toBeVisible();
  await expect(tools.locator("svg")).toHaveCount(0);
});

test("a brush released outside the chart commits the completed selection once", async ({
  page,
}) => {
  const reads = await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  const count = mainReads(reads).length;
  const chart = page.getByRole("region", { name: "Prompts over time", exact: true });
  // LayerChart attaches the brush just after it draws the bars.
  await expect(chart.locator(".lc-brush-context")).toBeAttached();
  const bounds = await chart.getByRole("img", { name: "Prompts over time" }).boundingBox();
  if (!bounds) throw new Error("The daily chart must have a rendered bounding box.");
  await page.mouse.move(bounds.x + bounds.width * 0.3, bounds.y + bounds.height * 0.4);
  await page.mouse.down();
  await page.mouse.move(bounds.x + bounds.width * 0.7, bounds.y + bounds.height * 0.4, {
    steps: 8,
  });
  await page.mouse.move(bounds.x + bounds.width * 0.7, bounds.y - 20);
  expect(mainReads(reads)).toHaveLength(count);
  await page.mouse.up();
  await expect.poll(() => mainReads(reads).length).toBe(count + 1);
  await ready(page);
  expect(mainReads(reads)).toHaveLength(count + 1);
});

test("truncated results explain their limit and hide incomplete charts", async ({ page }) => {
  await fixture(page);
  await page.route("**/api/insights/builder/query", async (route) => {
    const body: { request: BuilderRequest } = route.request().postDataJSON();
    const result: InsightResult = await page.evaluate(async (body) => {
      const fixturePath = "/src/demo/usage.ts";
      const { usageDemo } = await import(/* @vite-ignore */ fixturePath);
      return usageDemo(body, Date.now());
    }, body.request);
    await route.fulfill({
      json: {
        version: 1,
        result: { ...result, truncated: true },
        timing_ms: { queue: 0, database: 0, total: 0 },
        advice: [],
      },
    });
  });
  await page.goto("/#/insights?tab=usage");
  await expect(
    page.getByRole("alert").filter({ hasText: "This selection exceeds the chart's row limit" }),
  ).toBeVisible();
  await expect(page.getByRole("region", { name: "Prompts over time", exact: true })).toHaveCount(0);
  await expect(page.getByLabel("Usage totals")).toHaveCount(0);
});

test("cancelled and superseded responses cannot restore stale charts", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  const delayed = await holdNext(page, "models");
  await question(page, "Models");
  await delayed.started;
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(
    page.getByText("Analysis cancelled. Refresh to run it again.", { exact: true }),
  ).toBeVisible();
  delayed.release();
  await question(page, "Response length");
  await expect(
    page
      .getByRole("region", { name: "Average response length", exact: true })
      .locator("svg.lc-layout-svg")
      .first(),
  ).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Assistant messages by model", exact: true }),
  ).toHaveCount(0);
  const superseded = await holdNext(page, "turns");
  await question(page, "Turn duration");
  await superseded.started;
  await question(page, "Sessions");
  await expect(
    page
      .getByRole("region", { name: "Session spans", exact: true })
      .getByRole("img", { name: "Session spans" }),
  ).toBeVisible();
  superseded.release();
  await expect(page.getByRole("region", { name: "Recorded turn spans", exact: true })).toHaveCount(
    0,
  );
  await endRouting(page);
  await expect(
    page
      .getByRole("region", { name: "Session spans", exact: true })
      .getByRole("img", { name: "Session spans" }),
  ).toBeVisible();
  await expect(page.getByRole("region", { name: "Recorded turn spans", exact: true })).toHaveCount(
    0,
  );
});

test("phone presents the daily chart without horizontal overflow", async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights?tab=usage");
  await ready(page);
  await page.screenshot({ path: testInfo.outputPath("phone-fixture.png"), fullPage: true });
  await page.screenshot({ path: testInfo.outputPath("phone-first-screen.png") });
  const geometry = await page.evaluate(() => {
    const chart = document.querySelector('[aria-label="Prompts over time"] svg');
    return {
      width: document.documentElement.scrollWidth,
      viewport: innerWidth,
      chartTop: chart?.getBoundingClientRect().top,
    };
  });
  expect(geometry.width).toBeLessThanOrEqual(geometry.viewport);
  expect(geometry.chartTop).toBeLessThan(700);
  await page.getByRole("button", { name: "Filters", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Filter usage" })).toBeInViewport();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Close filters" }).click();
  await expect(page.getByRole("button", { name: "Filters", exact: true })).toBeFocused();
});
