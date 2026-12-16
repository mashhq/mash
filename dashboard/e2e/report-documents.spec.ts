import { expect, type Page, test } from "@playwright/test";
import { reflectionContext } from "../src/demo/reflection";
import { status } from "../src/demo/system";
import type { ReportDefinition, SavedDocument } from "../src/lib/reportDocuments";
import type { Wire } from "../src/lib/routes";

const period = { start: "2026-11-01T00:00:00Z", end: "2026-12-01T00:00:00Z", time_zone: "UTC" };

async function serve(page: Page) {
  let saved: SavedDocument = {
    id: "a".repeat(32),
    revision: 1,
    format_version: 1,
    created_at: period.start,
    updated_at: period.start,
    definition: {
      scope: { exclude_subagents: true },
      period: { mode: "month", month: "2026-11-01", offset: -1 },
      time_zone: "UTC",
      name: "Engineering review",
      sections: [
        { type: "builtin", id: "summary", kind: "summary", enabled: true, width: "wide" },
        { type: "builtin", id: "numbers", kind: "numbers", enabled: true, width: "normal" },
        { type: "builtin", id: "questions", kind: "questions", enabled: true, width: "normal" },
      ],
    },
  };
  const context = reflectionContext(period);
  const generations: { section_id: string; attempt: string }[] = [];
  const saves: ReportDefinition[] = [];
  let summary: Wire["ReportSectionResult"] | null = null;
  const receipts = new Map<string, Wire["ReportSectionWriting"]>();
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const body = route.request().method() === "POST" ? route.request().postDataJSON() : {};
    let json: unknown = {};
    if (path === "/api/status") json = status();
    else if (path === "/api/session") json = { required: false, signed_in: false };
    else if (path === "/api/insights/status") json = { available: true, message: "Ready" };
    else if (path === "/api/assistant") json = { enabled: true, model: "fixture-model" };
    else if (path === "/api/insights/time-zone") json = { time_zone: "UTC", source: "configured" };
    else if (path === "/api/insights/chats") json = { sources: [], chats: [], truncated: false };
    else if (path === "/api/insights/reports") json = { reports: [] };
    else if (path === "/api/topics")
      json = {
        status: { phrases: 3, unplaced: 0, rebuild: false },
        topics: [
          { id: "a1b2c3d4e5f60718", level: 0, title: "Session tokens", chats: 2, phrases: 3 },
        ],
        subject_status: { phrases: 2, unplaced: 0, rebuild: false },
        subjects: [
          { id: "5e6f7a8b9c0d1e2f", title: "PostgreSQL", chats: 2, mentions: 2, variants: ["pg"] },
        ],
      };
    else if (path === "/api/insights/questions/saved") json = { questions: [] };
    else if (path === "/api/insights/documents") {
      if (body.action === "save") {
        expect(body.expected_revision).toBe(saved.revision);
        saves.push(body.definition);
        saved = { ...saved, revision: saved.revision + 1, definition: body.definition };
      }
      json = { reports: [saved] };
    } else if (path === "/api/insights/documents/read") {
      json = {
        prepared: { report: saved, period, scope_key: "fixture-scope" },
        data: {
          context,
          memory_fingerprint: null,
          sections: [
            { id: "summary", kind: "summary", result: summary },
            { id: "questions", kind: "questions", result: null },
          ],
        },
      };
    } else if (path === "/api/insights/documents/writing") {
      json = receipts.get(body.section_id) ?? { state: "idle" };
    } else if (path === "/api/insights/documents/generate") {
      generations.push({ section_id: body.section_id, attempt: body.attempt });
      expect(body.expected_scope_key).toBe("fixture-scope");
      expect(body.consent).toBe(true);
      if (generations.length === 1) {
        json = {
          state: "failed",
          attempt: body.attempt,
          at: period.end,
          reason: "Fixture service unavailable",
        };
      } else {
        summary = {
          state: "current",
          saved: {
            format_version: 1,
            scope_key: "fixture-scope",
            history_fingerprint: "fixture",
            memory_fingerprint: null,
            chats: [],
            records: [],
            provenance: {
              generated_at: period.end,
              generated_by: { agent: "mashy", model: "fixture-model", via: "mashy" },
              period,
              source_revision: context.source_revision,
            },
            content: {
              kind: "summary",
              headline: "A focused engineering month",
              summary: "The section was written on an explicit retry.",
            },
          },
        };
        json = { state: "complete", attempt: body.attempt, at: period.end };
      }
      receipts.set(body.section_id, json as Wire["ReportSectionWriting"]);
    }
    await route.fulfill({ json });
  });
  return { generations, saves };
}

test("editing report contents does not generate text, and retry writes only the failed section", async ({
  page,
}, testInfo) => {
  const calls = await serve(page);
  await page.goto("/#/insights?tab=reports");
  await expect(
    page.getByRole("heading", { name: "Engineering review", exact: true }),
  ).toBeVisible();
  expect(calls.generations).toEqual([]);
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByLabel("Report title").fill("Hermes review");
  await page.getByRole("button", { name: "Move Summary down", exact: true }).click();
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Hermes review", exact: true })).toBeVisible();
  expect(calls.saves[0]?.sections[0]?.id).toBe("numbers");
  expect(calls.generations).toEqual([]);
  // Each section says how it was made; a section not written yet says nothing.
  await expect(page.getByText(/^Counted from \d/).first()).toBeVisible();
  const summary = page
    .locator(".written-section")
    .filter({ has: page.getByRole("heading", { name: "Summary", exact: true }) });
  await summary.getByRole("button", { name: "Generate this section", exact: true }).click();
  await expect(summary.getByRole("alert")).toHaveText("Fixture service unavailable");
  expect(calls.generations).toHaveLength(1);
  await summary.getByRole("button", { name: "Retry this section", exact: true }).click();
  await expect(page.getByRole("heading", { name: "A focused engineering month" })).toBeVisible();
  await expect(
    page.getByText(/^(A model’s reading of \d+ chats?|Written by a model)$/).first(),
  ).toBeVisible();
  expect(calls.generations.map((call) => call.section_id)).toEqual(["summary", "summary"]);
  expect(calls.generations[0]?.attempt).not.toBe(calls.generations[1]?.attempt);
  await expect(
    page.getByText("This section has not been written for this scope and period."),
  ).toHaveCount(1);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    window.scrollTo(0, 0);
  });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("report-reader-phone.png"), fullPage: true });
});

test("a report's scope can be limited to topics and subjects of choices", async ({ page }) => {
  const calls = await serve(page);
  await page.goto("/#/insights?tab=reports");
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByRole("combobox", { name: "Topics", exact: true }).click();
  await page.getByRole("option", { name: "Session tokens" }).click();
  await page.keyboard.press("Escape");
  await page.getByRole("combobox", { name: "Subjects of choices", exact: true }).click();
  await page.getByRole("option", { name: "PostgreSQL" }).click();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  await expect.poll(() => calls.saves.length).toBe(1);
  expect(calls.saves[0]?.scope.topics).toEqual(["a1b2c3d4e5f60718"]);
  expect(calls.saves[0]?.scope.subjects).toEqual(["5e6f7a8b9c0d1e2f"]);
});
