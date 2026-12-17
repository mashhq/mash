import { expect, type Page, test } from "@playwright/test";
import { demoPlan, demoQuestionAnswer } from "../src/demo/questionAnswer";
import { reflectionContext } from "../src/demo/reflection";
import { status } from "../src/demo/system";
import type { SavedDocument } from "../src/lib/reportDocuments";

const period = { start: "2026-11-01T00:00:00Z", end: "2026-12-01T00:00:00Z", time_zone: "UTC" };
const question = "Where did I get stuck?";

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
  const calls: { path: string; body: Record<string, unknown> }[] = [];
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
        calls.push({ path, body });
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
      calls.push({ path, body });
      expect(body.expected_scope_key).toBe("fixture-scope");
      expect(body.consent).toBe(true);
      if (body.alternative === 0 && body.approved !== "demo-approval") {
        json = { answer: demoQuestionAnswer(question, "waiting"), revision: saved.revision };
      } else {
        // The first answer keeps its plan in the report.
        if (!body.approved && body.alternative == null)
          saved = {
            ...saved,
            revision: saved.revision + 1,
            definition: {
              ...saved.definition,
              sections: saved.definition.sections.map((item) =>
                item.type === "question"
                  ? { ...item, plan: demoPlan, planned_at: period.end }
                  : item,
              ),
            },
          };
        json = { answer: demoQuestionAnswer(question), revision: saved.revision };
      }
    } else if (path.startsWith("/api/insights/questions/")) {
      calls.push({ path, body });
      json = path.endsWith("/save")
        ? { id: "c".repeat(32), phrasings: [question] }
        : path.endsWith("/saved")
          ? { questions: [] }
          : {};
    }
    await route.fulfill({ json });
  });
  return calls;
}

test("a report answers the person's own question, re-asks by another reading, and reads chats only once they approve", async ({
  page,
}, testInfo) => {
  const calls = await serve(page);
  await page.goto("/#/insights?tab=reports");
  await expect(page.getByRole("heading", { name: "Stuck review", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByLabel("Your own question").fill(question);
  await page.getByRole("button", { name: "Add question", exact: true }).click();
  await page.getByRole("combobox", { name: `History for ${question}` }).click();
  await page.getByRole("option", { name: "All history", exact: true }).click();
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  const section = page.getByRole("region", { name: question });
  await expect(section.getByText("All history · Report filters apply")).toBeVisible();
  expect(calls.find((call) => call.body.action === "save")?.body.definition).toMatchObject({
    period: { mode: "month", month: "2026-11-01" },
    sections: expect.arrayContaining([
      expect.objectContaining({ type: "question", period: "all_history" }),
    ]),
  });
  await expect(section.getByText(/^Answers come from stored notes and counts first/)).toBeVisible();
  // Opening the report asks nothing.
  expect(calls.filter((call) => call.path.endsWith("/documents/question"))).toEqual([]);
  await section.getByRole("button", { name: "Answer", exact: true }).click();
  await expect(section.getByText(/^Most stalls came from dependencies drifting/)).toBeVisible();
  await expect(section.getByText(/^Read as: Friction moments noted/)).toBeVisible();
  await expect(section.getByText("Clustered from 2 chats")).toBeVisible();
  await expect(section.getByText(/^Notes cover 4 of 9 chats/)).toBeVisible();
  await expect(section.getByRole("link", { name: "1" }).first()).toHaveAttribute(
    "href",
    /#\/chat\/parser-rewrite\?node=laptop&message=parser-rewrite-m4/,
  );
  // Another reading reads chats: it waits for the person's approval of a budget.
  await section.getByRole("button", { name: /^Read the chats themselves/ }).click();
  await expect(
    section.getByText(/^A model would test 230 candidate chapters in 61 chats/),
  ).toBeVisible();
  expect(calls.at(-1)?.body).toMatchObject({ alternative: 0, approved: null });
  await section.getByRole("button", { name: "Approve and read", exact: true }).click();
  await expect(section.getByText(/^Most stalls came from dependencies drifting/)).toBeVisible();
  expect(calls.at(-1)?.body).toMatchObject({ approved: "demo-approval" });
  // Saving keeps the method; "wrong" is noted for testing only.
  await section.getByRole("button", { name: "Save this question", exact: true }).click();
  await expect(section.getByRole("button", { name: "Saved", exact: true })).toBeDisabled();
  expect(calls.some((call) => call.path === "/api/insights/questions/save")).toBe(true);
  await section.getByRole("button", { name: "This answer is wrong", exact: true }).click();
  await expect(section.getByText(/^Noted as wrong/)).toBeVisible();
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByRole("combobox", { name: `History for ${question}` }).click();
  await page.getByRole("option", { name: "Report period", exact: true }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  await expect(section.getByText("Report period", { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "Answer", exact: true })).toBeVisible();
  await expect(section.getByText(/^Most stalls came from dependencies drifting/)).not.toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("report-question-phone.png"), fullPage: true });
});
