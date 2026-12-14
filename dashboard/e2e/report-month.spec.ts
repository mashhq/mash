import { expect, type Page, test } from "@playwright/test";
import { reflectionContext } from "../src/demo/reflection";
import { status } from "../src/demo/system";
import type { ReportDefinition, SavedDocument } from "../src/lib/reportDocuments";
import type { Wire } from "../src/lib/routes";

const zone = "Pacific/Auckland";
const period = { start: "2026-10-31T11:00:00Z", end: "2026-11-30T11:00:00Z", time_zone: zone };

async function serve(page: Page, written = true) {
  await page.clock.setFixedTime(new Date("2026-12-14T12:00:00Z"));
  const definition: ReportDefinition = {
    name: "Your month",
    time_zone: zone,
    scope: { exclude_subagents: true },
    period: { mode: "month", month: "2026-11-01", offset: -1 },
    sections: (["summary", "numbers", "questions"] as const).map((kind) => ({
      type: "builtin",
      id: kind,
      kind,
      enabled: true,
      width: "normal",
    })),
  };
  let saved: SavedDocument = {
    id: "a".repeat(32),
    revision: 1,
    format_version: 1,
    created_at: period.start,
    updated_at: period.start,
    definition,
  };
  const context = reflectionContext(period);
  const summary: Wire["ReportSectionResult"] = {
    state: "current",
    saved: {
      format_version: 1,
      scope_key: "month-scope",
      history_fingerprint: "history",
      memory_fingerprint: null,
      chats: [],
      records: [],
      provenance: {
        period,
        source_revision: context.source_revision,
        generated_at: period.end,
        generated_by: { via: "mashy", model: "fixture", agent: null },
      },
      content: {
        kind: "summary",
        headline: "A focused month",
        summary: "Your saved monthly reflection.",
      },
    },
  };
  let group: Wire["ReportSectionWriting"] = { state: "idle" };
  let section: Wire["ReportSectionWriting"] = { state: "idle" };
  const starts: Wire["ReportMonthPreset"][] = [];
  const reads: Wire["ReportMonthPreset"][] = [];
  const retries: string[] = [];
  const saves: ReportDefinition[] = [];
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const body = route.request().method() === "POST" ? route.request().postDataJSON() : {};
    let json: unknown = {};
    if (path === "/api/status") json = status();
    else if (path === "/api/session") json = { required: false, signed_in: false };
    else if (path === "/api/assistant") json = { enabled: true, model: "fixture" };
    else if (path === "/api/insights/status") json = { available: true, message: "Ready" };
    else if (path === "/api/insights/time-zone") json = { time_zone: zone, source: "configured" };
    else if (path === "/api/insights/chats") json = { sources: [], chats: [], truncated: false };
    else if (path === "/api/insights/reports") json = { reports: [] };
    else if (path === "/api/insights/documents/month" || path === "/api/insights/documents/read") {
      const monthly = path.endsWith("/month");
      if (monthly) reads.push(body);
      json = {
        prepared: {
          report: saved,
          period,
          scope_key: "month-scope",
          ...(monthly ? { preset: body } : {}),
        },
        data: {
          context,
          memory_fingerprint: null,
          sections: [
            { id: "summary", kind: "summary", result: written ? summary : null },
            { id: "questions", kind: "questions", result: null },
          ],
        },
      };
    } else if (path === "/api/insights/documents/month/generate") {
      starts.push(body);
      group = {
        state: "failed",
        attempt: "b".repeat(32),
        at: period.end,
        reason: "Retry failed sections.",
      };
      section = { ...group, reason: "Fixture summary failure" };
      json = group;
    } else if (path === "/api/insights/documents/month/writing") json = group;
    else if (path === "/api/insights/documents/writing")
      json = body.section_id === "summary" ? section : { state: "idle" };
    else if (path === "/api/insights/documents/generate") {
      expect(body.preset).toEqual({ month: "2026-11-01", time_zone: zone });
      expect(body.expected_scope_key).toBe("month-scope");
      retries.push(body.section_id);
      written = true;
      section = { state: "complete", attempt: body.attempt, at: period.end };
      json = section;
    } else if (path === "/api/insights/documents") {
      if (body.action === "save") {
        expect(body.id).toBeUndefined();
        expect(body.expected_revision).toBeUndefined();
        saves.push(body.definition);
        saved = { ...saved, id: "c".repeat(32), definition: body.definition };
      }
      json = { reports: [saved] };
    }
    await route.fulfill({ json });
  });
  return { starts, reads, retries, saves };
}

test("monthly preset preserves its local calendar and customizes without generating text", async ({
  page,
}, testInfo) => {
  const calls = await serve(page);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: "A focused month" })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("month-reader-phone.png"), fullPage: true });
  expect(calls.reads[0]).toEqual({ month: "2026-11-01", time_zone: zone });
  expect(calls.starts).toHaveLength(0);
  await page.getByRole("button", { name: "Customize report" }).click();
  await page.getByLabel("Report title").fill("Engineering retrospective");
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: "Engineering retrospective", exact: true }),
  ).toBeVisible();
  expect(calls.saves[0]?.period).toEqual({ mode: "month", month: "2026-11-01", offset: -1 });
  expect(calls.saves[0]?.time_zone).toBe(zone);
  expect(calls.starts).toHaveLength(0);
  expect(calls.retries).toHaveLength(0);
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({
    path: testInfo.outputPath("month-customized-phone.png"),
    fullPage: true,
  });
});

test("automatic month failure stays failed and an explicit retry carries its preset identity", async ({
  page,
}) => {
  const calls = await serve(page, false);
  await page.goto("/#/insights");
  await expect(page.getByText("Fixture summary failure", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Refresh evidence" }).click();
  await expect(page.getByRole("button", { name: "Retry this section", exact: true })).toBeVisible();
  expect(calls.starts).toHaveLength(1);
  await page.getByRole("button", { name: "Retry this section", exact: true }).click();
  await expect(page.getByRole("heading", { name: "A focused month" })).toBeVisible();
  expect(calls.retries).toEqual(["summary"]);
  expect(calls.starts).toHaveLength(1);
});

test("monthly report keeps the install guidance when the Insights runtime is absent", async ({
  page,
}) => {
  const calls = await serve(page, false);
  await page.route("**/api/insights/documents/month", (route) =>
    route.fulfill({
      status: 503,
      json: {
        error: {
          kind: "configuration",
          message: "This Mash server has no Mash Insights runtime running.",
          recommended_action: "insights install",
          retryable: false,
        },
      },
    }),
  );
  await page.goto("/#/insights");
  await expect(
    page.getByRole("heading", { name: "Install Insights to reflect on your month" }),
  ).toBeVisible();
  await expect(page.getByText("mash insights install", { exact: true })).toBeVisible();
  expect(calls.starts).toHaveLength(0);
});
