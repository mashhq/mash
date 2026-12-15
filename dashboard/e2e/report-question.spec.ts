import { expect, type Page, test } from "@playwright/test";
import { demoQuestionAnswer } from "../src/demo/questionAnswer";
import { reflectionContext } from "../src/demo/reflection";
import { status } from "../src/demo/system";
import type { SavedDocument } from "../src/lib/reportDocuments";

const period = { start: "2026-11-01T00:00:00Z", end: "2026-12-01T00:00:00Z", time_zone: "UTC" };
const question = "Where did I get stuck this month?";

async function serve(page: Page) {
  let saved: SavedDocument = {
    id: "b".repeat(32),
    revision: 1,
    format_version: 1,
    created_at: period.start,
    updated_at: period.start,
    definition: {
      scope: { exclude_subagents: true },
      period: { mode: "month", month: "2026-11-01", offset: -1 },
      time_zone: "UTC",
      name: "Stuck review",
      sections: [
        { type: "builtin", id: "numbers", kind: "numbers", enabled: true, width: "normal" },
      ],
    },
  };
  const context = reflectionContext(period);
  const asked: Record<string, unknown>[] = [];
  let answered = false;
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
    else if (path === "/api/insights/documents") {
      if (body.action === "save") {
        expect(body.expected_revision).toBe(saved.revision);
        saved = { ...saved, revision: saved.revision + 1, definition: body.definition };
      }
      json = { reports: [saved] };
    } else if (path === "/api/insights/documents/read") {
      json = {
        prepared: { report: saved, period, scope_key: "fixture-scope" },
        data: { context, memory_fingerprint: null, sections: [] },
      };
    } else if (path === "/api/insights/documents/question") {
      asked.push(body);
      expect(body.expected_scope_key).toBe("fixture-scope");
      if (!body.run) {
        json = answered
          ? { state: "current", answer: demoQuestionAnswer(question), revision: saved.revision }
          : { state: "none", revision: saved.revision };
      } else if (body.approved === "demo-approval") {
        answered = true;
        json = { state: "current", answer: demoQuestionAnswer(question), revision: saved.revision };
      } else {
        // The first answer keeps its plan in the report and waits for approval.
        saved = { ...saved, revision: saved.revision + 1 };
        json = {
          state: "current",
          answer: demoQuestionAnswer(question, true),
          revision: saved.revision,
        };
      }
    }
    await route.fulfill({ json });
  });
  return asked;
}

test("a report answers the person's own question, and reads chats only once they approve", async ({
  page,
}, testInfo) => {
  const asked = await serve(page);
  await page.goto("/#/insights?tab=reports");
  await expect(page.getByRole("heading", { name: "Stuck review", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByLabel("Your own question").fill(question);
  await page.getByRole("button", { name: "Add question", exact: true }).click();
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  const section = page.getByRole("region", { name: question });
  await expect(section.getByText(/^Not answered yet/)).toBeVisible();
  // Opening the report only reads: nothing is answered until the press.
  expect(asked.every((body) => body.run === false)).toBe(true);
  await section.getByRole("button", { name: "Answer", exact: true }).click();
  await expect(
    section.getByText(/^Reading 6 chats with your model would send about/),
  ).toBeVisible();
  const run = asked.find((body) => body.run === true);
  expect(run).toMatchObject({ consent: true, approved: null, section_id: expect.any(String) });
  await section.getByRole("button", { name: "Read 6 chats", exact: true }).click();
  await expect(section.getByText(/^Most stalls came from dependencies drifting/)).toBeVisible();
  expect(asked.filter((body) => body.run === true).at(-1)?.approved).toBe("demo-approval");
  await expect(section.getByText("Clustered from 2 chats")).toBeVisible();
  await expect(section.getByText("Covers 3 of 9 chats")).toBeVisible();
  await expect(section.getByRole("link", { name: "1" }).first()).toHaveAttribute(
    "href",
    /#\/chat\/parser-rewrite\?node=laptop&message=parser-rewrite-m4/,
  );
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("report-question-phone.png"), fullPage: true });
});
