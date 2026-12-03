import { expect, type Page, test } from "@playwright/test";

const source = {
  id: "local",
  node: "laptop",
  revision: 1,
  record_revision: "1",
  schema_version: 62,
  coverage: "complete",
};
const rows = [
  ["2026-11-02", "codex", 12],
  ["2026-11-02", "claude-code", 8],
  ["2026-11-09", "codex", 17],
  ["2026-11-09", "claude-code", 11],
];

async function fixture(page: Page): Promise<void> {
  await page.addInitScript(() => {
    let change: ((event: MessageEvent) => void) | undefined;
    class Events {
      onopen = null;
      onerror = null;
      addEventListener(_type: string, handler: (event: MessageEvent) => void) {
        change = handler;
      }
      close() {}
    }
    Object.defineProperty(window, "EventSource", { value: Events });
    Object.defineProperty(window, "insightHistoryChanged", {
      value: () =>
        change?.(
          new MessageEvent("change", {
            data: JSON.stringify({ node: null, chats: [], all: true, records: true }),
          }),
        ),
    });
  });
  await page.route("**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/insights/status")
      return route.fulfill({
        json: { available: true, message: "Ready", default_scope: "local", shared_available: true },
      });
    if (path === "/api/assistant")
      return route.fulfill({ json: { enabled: true, model: "fixture-model" } });
    if (path === "/api/insights/interpret")
      return route.fulfill({
        json: {
          kind: "experiments",
          model: "fixture-model",
          snapshot_id: "fixture-1",
          analyzed_messages: 1,
          matched_messages: 1,
          truncated: false,
          sql: null,
          sources: [{ id: "local", node: "laptop" }],
          groups: [
            {
              title: "Search experiment",
              summary: "One recorded measurement under a warm cache.",
              measurements: [{ name: "Warm cache", value: 42, unit: "ms" }],
              evidence: [
                {
                  source_id: "local",
                  chat_id: "example-chat",
                  message_id: "measurement",
                  quote: "Warm-cache latency was 42 ms.",
                },
              ],
            },
          ],
        },
      });
    if (path === "/api/insights/schema")
      return route.fulfill({
        json: {
          format_version: 1,
          tables: [
            {
              name: "chats",
              description: "Canonical conversations",
              columns: [{ name: "agent", type: "VARCHAR" }],
            },
          ],
        },
      });
    if (path === "/api/insights/query") {
      const request = route.request().postDataJSON();
      if (request.sql === "bad sql")
        return route.fulfill({
          status: 400,
          json: { error: { message: "Syntax error near bad" } },
        });
      const evidence = request.sql.includes("AS chat_id");
      return route.fulfill({
        json: {
          columns: evidence
            ? [
                { name: "chat_id", type: "VARCHAR" },
                { name: "node_id", type: "VARCHAR" },
                { name: "title", type: "VARCHAR" },
              ]
            : [
                { name: "week", type: "VARCHAR" },
                { name: "agent", type: "VARCHAR" },
                { name: "conversations", type: "BIGINT" },
              ],
          rows: evidence ? [["example-chat", "laptop", "Ship the release"]] : rows,
          truncated: false,
          warnings: [],
          visualization: request.chart ?? null,
          provenance: {
            sql: request.sql,
            parameters: request.parameters,
            snapshot_id: "fixture-1",
            sources: [source],
            executed_at: "2026-11-20T12:00:00Z",
          },
        },
      });
    }
    if (path === "/api/insights/reports") {
      const request = route.request().postDataJSON();
      const reports =
        request.action === "save"
          ? [
              {
                id: "1".repeat(32),
                revision: 1,
                created_at: "2026-11-20T12:00:00Z",
                updated_at: "2026-11-20T12:00:00Z",
                definition: request.definition,
                result: null,
                needs_refresh: true,
              },
            ]
          : [];
      return route.fulfill({ json: { reports, deleted: null } });
    }
    if (path === "/api/session")
      return route.fulfill({ json: { required: false, signed_in: false } });
    if (path === "/api/setup") return route.fulfill({ status: 404 });
    if (path === "/api/chats")
      return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
    if (path === "/api/services/fleet")
      return route.fulfill({ json: { enabled: false, revision: null, actions: [], services: [] } });
    return route.fulfill({ json: {} });
  });
}

test("shows a chart, traces evidence and saves an inspectable rolling report", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights");
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
  await page.getByRole("button", { name: "2026-11-02, codex, 12", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("Ship the release");
  await expect(page.getByRole("link", { name: "Open conversation" })).toHaveAttribute(
    "href",
    /example-chat.*node=laptop/,
  );
  await page.getByRole("button", { name: "Close evidence" }).click();
  await page.getByRole("button", { name: "Save report", exact: true }).click();
  await page.getByLabel("Name", { exact: true }).fill("Weekly review");
  await page.getByRole("radio", { name: "Rolling", exact: true }).click();
  await page.getByLabel("Last days").fill("14");
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("dialog").getByRole("button", { name: "Save report", exact: true }).click();
  expect((await saved).postDataJSON().definition.period).toEqual({ mode: "rolling", days: 14 });
  await expect(page.getByRole("status")).toContainText("Saved Weekly review");
});

test("SQL errors remain actionable and bound parameters reach the query", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=explore");
  await page.getByRole("radio", { name: "SQL", exact: true }).click();
  await page.getByLabel("Read-only SQL").fill("bad sql");
  await page.getByLabel("Bound parameters").fill('{"agent":"codex"}');
  await page.getByRole("button", { name: "Run query", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("Syntax error near bad");
  await page.getByLabel("Read-only SQL").fill("SELECT agent FROM chats");
  const sent = page.waitForRequest((request) => request.url().endsWith("/api/insights/query"));
  await page.getByRole("button", { name: "Run query", exact: true }).click();
  expect((await sent).postDataJSON().parameters).toEqual({ agent: "codex" });
  await expect(page.getByRole("alert")).toBeHidden();
});

test("source changes clear the displayed result until an explicit refresh", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights");
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
  await page.evaluate(() => {
    const changed = Reflect.get(window, "insightHistoryChanged");
    changed();
  });
  await expect(
    page.getByText("History changed. Previous results have been cleared.", { exact: false }),
  ).toBeVisible();
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeHidden();
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
});

test("phone layout contains the chart and exports SVG and CSV", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.goto("/#/insights");
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  for (const format of ["SVG", "CSV"]) {
    const downloaded = page.waitForEvent("download");
    await page.getByRole("button", { name: format, exact: true }).click();
    expect((await downloaded).suggestedFilename()).toBe(`mash-insights.${format.toLowerCase()}`);
  }
});

test("model analysis requires explicit consent and links its measured evidence", async ({
  page,
}) => {
  await fixture(page);
  let requests = 0;
  page.on("request", (request) => {
    if (request.url().includes("/api/insights/interpret")) requests += 1;
  });
  await page.goto("/#/insights?report=experiments");
  await page.getByRole("button", { name: "Review and analyze" }).click();
  await expect(page.getByRole("dialog")).toContainText("80 matching dialogue messages");
  expect(requests).toBe(0);
  await page.getByRole("button", { name: "Send and analyze" }).click();
  await expect(page.getByRole("heading", { name: "Search experiment" })).toBeVisible();
  expect(requests).toBe(1);
  await page.getByText("1 supporting messages", { exact: true }).click();
  await expect(page.getByRole("link", { name: "Open conversation" })).toHaveAttribute(
    "href",
    /message=measurement/,
  );
  await page.getByRole("button", { name: "Exclude from this view" }).click();
  await expect(page.getByRole("heading", { name: "Search experiment" })).toBeHidden();
});
