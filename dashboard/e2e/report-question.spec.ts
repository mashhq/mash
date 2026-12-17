import { expect, type Page, test } from "@playwright/test";
import { demoQuestionAnswer } from "../src/demo/questionAnswer";
import { reflectionContext } from "../src/demo/reflection";
import { status } from "../src/demo/system";
import type { SavedDocument } from "../src/lib/reportDocuments";

const period = { start: "2026-11-01T00:00:00Z", end: "2026-12-01T00:00:00Z", time_zone: "UTC" };
const question = "Where did I get stuck?";

async function serve(page: Page, withQuestion = false) {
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
  if (withQuestion)
    saved.definition.sections.push({
      type: "question",
      id: "question",
      question,
      enabled: true,
      width: "normal",
      period: "report",
    });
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
    } else if (path === "/api/insights/documents/question/stream") {
      calls.push({ path, body });
      expect(body.expected_scope_key).toBe("fixture-scope");
      expect(body.consent).toBe(true);
      expect(body.expected_revision).toBe(saved.revision);
      expect(body).not.toHaveProperty("approved");
      expect(body).not.toHaveProperty("alternative");
      json = { answer: demoQuestionAnswer(question), revision: saved.revision };
    } else if (path.startsWith("/api/insights/questions/")) {
      calls.push({ path, body });
      json = path.endsWith("/save")
        ? { id: "c".repeat(32), phrasings: [question] }
        : path.endsWith("/saved")
          ? { questions: [] }
          : {};
    }
    if (path === "/api/insights/documents/question/stream")
      await route.fulfill({
        contentType: "text/event-stream",
        body: `data: ${JSON.stringify({ type: "done", answered: json })}\n\n`,
      });
    else await route.fulfill({ json });
  });
  return calls;
}

test("a report answers directly on request and keeps the selected history period", async ({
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
  await expect(
    section.getByText(/^Answer sends your question and retrieved evidence/),
  ).toBeVisible();
  // Opening the report asks nothing.
  expect(calls.filter((call) => call.path.endsWith("/documents/question/stream"))).toEqual([]);
  await section.getByRole("button", { name: "Save question", exact: true }).click();
  await expect(section.getByRole("button", { name: "Question saved" })).toBeDisabled();
  expect(calls.find((call) => call.path.endsWith("/questions/save"))?.body).toEqual({ question });
  await section.getByRole("button", { name: "Answer", exact: true }).click();
  await expect(
    section.getByText("CI failed twice on a stale lockfile.", { exact: false }),
  ).toBeVisible();
  await expect(section.getByText(/^Notes cover four of nine chats/)).toBeVisible();
  await expect(section.getByRole("link", { name: "Source 1" })).toHaveAttribute(
    "href",
    "#/chat/parser-rewrite?node=laptop&message=parser-rewrite-m4",
  );
  expect(calls.filter((call) => call.body.action === "save")).toHaveLength(1);
  await section.getByRole("button", { name: "Answer again", exact: true }).click();
  await expect(section.getByRole("button", { name: "Answer again", exact: true })).toBeEnabled();
  expect(calls.filter((call) => call.path.endsWith("/documents/question/stream"))).toHaveLength(2);
  expect(calls.filter((call) => call.body.action === "save")).toHaveLength(1);
  await page.getByRole("button", { name: "Edit report", exact: true }).click();
  await page.getByRole("combobox", { name: `History for ${question}` }).click();
  await page.getByRole("option", { name: "Report period", exact: true }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.getByRole("button", { name: "Save and read", exact: true }).click();
  await expect(section.getByText("Report period", { exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "Answer", exact: true })).toBeVisible();
  await expect(
    section.getByText("CI failed twice on a stale lockfile.", { exact: false }),
  ).not.toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath("report-question-phone.png"), fullPage: true });
});

test("a report shows lookup activity and cancels without caching unfinished answers", async ({
  page,
}) => {
  await serve(page, true);
  await page.addInitScript(() => {
    const fetch = window.fetch.bind(window);
    window.fetch = (input, init) => {
      if (String(input) !== "/api/insights/documents/question/stream") return fetch(input, init);
      let cleanup = () => {};
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          const receive = (event: Event) => {
            if (event instanceof CustomEvent)
              controller.enqueue(
                new TextEncoder().encode(`data: ${JSON.stringify(event.detail)}\n\n`),
              );
          };
          window.addEventListener("report-test-answer", receive);
          cleanup = () => window.removeEventListener("report-test-answer", receive);
        },
        cancel() {
          cleanup();
        },
      });
      return Promise.resolve(
        new Response(body, { headers: { "Content-Type": "text/event-stream" } }),
      );
    };
  });
  await page.goto("/#/insights?tab=reports");
  const section = page.getByRole("region", { name: question });
  const send = async (detail: unknown) =>
    page.evaluate((detail) => {
      window.dispatchEvent(new CustomEvent("report-test-answer", { detail }));
    }, detail);
  const snapshot = { phase: "looking", lookups: 2 };
  await section.getByRole("button", { name: "Answer", exact: true }).click();
  await send({ type: "progress", snapshot });
  await expect(section.getByLabel("Answer progress")).toContainText("Reading the evidence");
  await send({ type: "progress", snapshot: { phase: "answering", lookups: 2 } });
  await expect(section.getByLabel("Answer progress")).toContainText("Answering your question");
  await section.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(section.getByRole("alert")).toHaveText("Stopped.");
  await expect(section.getByLabel("Answer progress")).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Answer", exact: true })).toBeEnabled();
  await section.getByRole("button", { name: "Answer", exact: true }).click();
  await send({ type: "done", answered: { answer: demoQuestionAnswer(question), revision: 1 } });
  await expect(
    section.getByText("CI failed twice on a stale lockfile.", { exact: false }),
  ).toBeVisible();
  await expect(section.getByRole("button", { name: "Answer again", exact: true })).toBeEnabled();
});
