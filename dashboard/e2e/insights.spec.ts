import { readFile } from "node:fs/promises";
import { expect, type Page, test } from "@playwright/test";
import distributions from "../src/stories/insightDistributions.json" with { type: "json" };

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

async function fixture(page: Page, vegaSix = false): Promise<void> {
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
        json: { available: true, message: "Ready" },
      });
    if (path === "/api/assistant")
      return route.fulfill({ json: { enabled: true, model: "fixture-model" } });
    if (path === "/api/insights/time-zone")
      return route.fulfill({ json: { time_zone: "UTC", source: "configured" } });
    if (path === "/api/insights/interpret")
      return route.fulfill({
        json: {
          kind: "experiments",
          model: "fixture-model",
          source_revision: "fixture-1",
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
      if (request.sql === "select provider from chats")
        return route.fulfill({
          status: 400,
          json: {
            error: {
              kind: "usage",
              message:
                'column "provider" does not exist (line 1, column 8). chats has columns: agent.',
              retryable: false,
            },
          },
        });
      const evidence = request.sql.includes("AS chat_id");
      const repeated = request.sql.includes("AS instruction");
      return route.fulfill({
        json: {
          columns: evidence
            ? [
                { name: "chat_id", type: "VARCHAR" },
                { name: "node_id", type: "VARCHAR" },
                { name: "title", type: "VARCHAR" },
                { name: "message_id", type: "VARCHAR" },
                { name: "source_id", type: "VARCHAR" },
              ]
            : repeated
              ? [
                  { name: "instruction", type: "VARCHAR" },
                  { name: "occurrences", type: "BIGINT" },
                  { name: "conversations", type: "BIGINT" },
                ]
              : [
                  { name: "week", type: "VARCHAR" },
                  { name: "agent", type: "VARCHAR" },
                  { name: "conversations", type: "BIGINT" },
                ],
          rows: evidence
            ? [["example-chat", "laptop", "Ship the release", "guidance", "local"]]
            : repeated
              ? [["Run focused tests before committing.", 2, 2]]
              : rows,
          truncated: false,
          warnings: [],
          // Plain bars from the hint; the dashboard ignores the Vega-Lite beside it.
          visualization:
            vegaSix && request.chart ? { ...request.chart, type: "bar" } : (request.chart ?? null),
          vega_lite:
            vegaSix && !evidence && !repeated
              ? {
                  $schema: "https://vega.github.io/schema/vega-lite/v6.4.1.json",
                  data: {
                    values: rows.map(([week, agent, conversations], __mash_row) => ({
                      week,
                      agent,
                      conversations,
                      __mash_row,
                    })),
                  },
                  mark: "bar",
                  encoding: {
                    x: { field: "week", type: "nominal" },
                    y: { field: "conversations", type: "quantitative" },
                    color: { field: "agent", type: "nominal" },
                  },
                }
              : null,
          provenance: {
            sql: request.sql,
            parameters: request.parameters,
            source_revision: "fixture-1",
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

test("offers server connection recovery when Insights is unavailable", async ({ page }) => {
  await fixture(page);
  await page.route("**/api/insights/status", (route) =>
    route.fulfill({
      json: {
        available: false,
        message: "Mash Insights is unavailable.",
      },
    }),
  );
  await page.goto("/#/insights?tab=overview");
  await expect(page.getByRole("heading", { name: "Insights is unavailable" })).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Check your Mash server connection" }),
  ).toHaveAttribute("href", "#/settings");
  await expect(page.getByText(/Mashlytics|Powered by/i)).toHaveCount(0);
});

test("plain bars draw without eval and keep SVG evidence identities on phones", async ({
  page,
}) => {
  await fixture(page, true);
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: {
        ...response.headers(),
        "content-security-policy": "script-src 'self' 'unsafe-inline'; img-src 'self' data:",
      },
    });
  });
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto("/#/insights?tab=overview");
  const bars = page.locator(".chart-view .lc-bar");
  await expect(bars).toHaveCount(4);
  await bars.first().click();
  await expect(page.getByRole("dialog")).toContainText("Ship the release");
  await page.getByRole("button", { name: "Close evidence" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(bars).toHaveCount(4);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(errors).toEqual([]);
});

test("shows a chart, traces evidence and saves an inspectable rolling report", async ({ page }) => {
  await fixture(page);
  // A new report counts its days in the home time zone.
  await page.route("**/api/insights/time-zone*", (route) =>
    route.fulfill({ json: { time_zone: "Asia/Tokyo", source: "configured" } }),
  );
  await page.goto("/#/insights?tab=overview");
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
  await expect(page.getByText(/Mashlytics|Powered by/i)).toHaveCount(0);
  await page.getByText("Inspect chart values", { exact: true }).click();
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
  await expect(page.getByLabel("Time zone")).toHaveValue("Asia/Tokyo");
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("dialog").getByRole("button", { name: "Save report", exact: true }).click();
  const definition = (await saved).postDataJSON().definition;
  expect(definition.period).toEqual({ mode: "rolling", days: 14 });
  expect(definition.time_zone).toBe("Asia/Tokyo");
  await expect(page.getByRole("status")).toContainText("Saved Weekly review");
});

for (const kind of ["pie", "donut", "histogram", "horizontal"] as const) {
  test(`native ${kind} charts render on a phone and retain saved options`, async ({ page }) => {
    await fixture(page);
    await page.setViewportSize({ width: 390, height: 844 });
    const result = distributions[kind];
    const selection = {
      chats: [{ source_id: "local", chat_id: "selected-chat" }],
      turns: null,
      start: 1793491200000,
      end: 1796083200000,
      projects: ["mash"],
      agents: ["codex"],
      sources: ["local"],
      exclude_subagents: true,
    };
    await page.route("**/api/insights/query", (route) =>
      route.fulfill({
        json: {
          ...result,
          provenance: { ...result.provenance, scope: selection, excluded_undated_messages: 2 },
        },
      }),
    );
    await page.goto("/#/insights?tab=overview");
    const chart = page.getByRole("img", { name: result.visualization.title });
    await expect(chart.locator("svg.lc-layout-svg").first()).toBeVisible();
    await expect(chart.locator(".lc-bar, .lc-arc-line").first()).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    // The exported picture carries its colours, not the page's variables.
    const downloaded = page.waitForEvent("download");
    await page.getByRole("button", { name: "SVG", exact: true }).click();
    const exported = await readFile(await (await downloaded).path(), "utf8");
    expect(exported).toMatch(/fill: rgb\(/);
    expect(exported).not.toMatch(/(fill|stroke): var\(/);
    if (kind === "histogram") {
      await chart.locator(".lc-bar").nth(2).click();
      await expect(page.getByLabel("Selected chart values")).toContainText("Count");
      await expect(page.getByRole("dialog")).toHaveCount(0);
    }
    await page.getByRole("button", { name: "Save report", exact: true }).click();
    await page.getByLabel("Name", { exact: true }).fill(`${kind} report`);
    const saved = page.waitForRequest(
      (request) =>
        request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
    );
    await page
      .getByRole("dialog")
      .getByRole("button", { name: "Save report", exact: true })
      .click();
    const definition = (await saved).postDataJSON().definition;
    expect(definition.selection).toEqual(selection);
    expect(definition.chart).toMatchObject(
      Object.fromEntries(
        Object.entries(result.visualization).filter(([, value]) => value !== null),
      ),
    );
  });
}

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

test("a mistake in the query is explained under the editor without a retry", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=explore");
  await page.getByRole("radio", { name: "SQL", exact: true }).click();
  await page.getByLabel("Read-only SQL").fill("select provider from chats");
  await page.getByRole("button", { name: "Run query", exact: true }).click();
  const problem = page.locator(".editor").getByRole("alert");
  await expect(problem).toHaveText(
    'column "provider" does not exist (line 1, column 8). chats has columns: agent.',
  );
  await expect(page.getByText("Could not run the analysis")).toBeHidden();
  await expect(page.getByRole("button", { name: "Retry" })).toBeHidden();
  await page.getByLabel("Read-only SQL").fill("SELECT agent FROM chats");
  await page.getByRole("button", { name: "Run query", exact: true }).click();
  await expect(page.getByRole("alert")).toBeHidden();
});

test("the SQL and its parameters are coloured as they are typed, and run from the keyboard", async ({
  page,
}) => {
  await fixture(page);
  await page.goto("/#/insights?tab=explore");
  await page.getByRole("radio", { name: "SQL", exact: true }).click();
  const field = page.getByLabel("Read-only SQL");
  const copy = page.locator(".code-field", { has: field }).locator("pre");
  // The coloured copy is hidden from screen readers; the textarea is read.
  await expect(copy).toHaveAttribute("aria-hidden", "true");
  await field.fill("");
  await field.pressSequentially("SELECT agent FROM chats");
  await expect(copy).toHaveText("SELECT agent FROM chats\n");
  const keyword = copy.locator("span", { hasText: "SELECT" });
  await expect(keyword).toHaveCSS(
    "color",
    await page.evaluate(() => {
      const probe = document.createElement("span");
      probe.style.color = "var(--code-keyword)";
      document.body.append(probe);
      const colour = getComputedStyle(probe).color;
      probe.remove();
      return colour;
    }),
  );
  await field.press("End");
  await field.pressSequentially(" WHERE agent = 'codex'");
  await expect(copy.locator("span", { hasText: "'codex'" })).toHaveCount(1);
  await expect(field).toHaveCSS("color", "rgba(0, 0, 0, 0)");
  const parameters = page.getByLabel("Bound parameters");
  await parameters.fill('{"limit": 5}');
  await expect(
    page.locator(".code-field", { has: parameters }).locator("span", { hasText: "5" }),
  ).toHaveCount(1);
  const sent = page.waitForRequest((request) => request.url().endsWith("/api/insights/query"));
  await field.press("ControlOrMeta+Enter");
  const body = (await sent).postDataJSON();
  expect(body.sql).toBe("SELECT agent FROM chats WHERE agent = 'codex'");
  expect(body.parameters).toEqual({ limit: 5 });
});

test("source changes clear the displayed result until an explicit refresh", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights?tab=overview");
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

test("phone layout exports charts under the dashboard image security policy", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fixture(page);
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: { ...response.headers(), "content-security-policy": "img-src 'self' data:" },
    });
  });
  await page.goto("/#/insights?tab=overview");
  await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  for (const format of ["SVG", "CSV", "PNG"]) {
    const downloaded = page.waitForEvent("download");
    await page.getByRole("button", { name: format, exact: true }).click();
    const file = await downloaded;
    expect(file.suggestedFilename()).toBe(`mash-insights.${format.toLowerCase()}`);
    if (format === "SVG") {
      const contents = await readFile((await file.path()) ?? "", "utf8");
      expect(contents).toContain(">Conversations by week</text>");
      expect(contents).toContain(">Codex</text>");
      expect(contents).toContain(">Claude Code</text>");
    }
    if (format === "PNG") {
      const contents = await readFile((await file.path()) ?? "");
      expect(contents.subarray(0, 8)).toEqual(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]));
    }
  }
});

test("chart image failures produce an actionable export error", async ({ page }) => {
  await fixture(page);
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: { ...response.headers(), "content-security-policy": "img-src 'none'" },
    });
  });
  await page.goto("/#/insights?tab=overview");
  await page.getByRole("img", { name: "Conversations by week" }).waitFor();
  await page.getByRole("button", { name: "PNG", exact: true }).click();
  await expect(page.getByRole("alert")).toHaveText(
    "The chart image could not be rendered. Try exporting SVG.",
  );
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

test("repeated instructions prepare an evidence handoff and an editable skill download", async ({
  page,
}) => {
  await fixture(page);
  await page.goto("/#/insights?report=repeated-instructions");
  await page.getByRole("radio", { name: "Table", exact: true }).click();
  await page.getByRole("button", { name: "Evidence", exact: true }).click();
  await page.getByRole("button", { name: "Prepare memory handoff", exact: true }).click();
  const handoff = page.getByLabel("Memory handoff", { exact: true });
  await expect(handoff).toHaveValue(/\/mash:save-memory/);
  await expect(handoff).toHaveValue(/Run focused tests before committing\./);
  await expect(handoff).toHaveValue(/"message_id": "guidance"/);
  await page.getByRole("button", { name: "Close draft", exact: true }).click();
  await page.getByRole("button", { name: "Draft skill", exact: true }).click();
  const draft = page.getByLabel("SKILL.md draft", { exact: true });
  await expect(draft).toHaveValue(/Run focused tests before committing\./);
  await draft.fill(
    "---\nname: tested-guidance\ndescription: Check changes.\n---\n\nRun the focused checks.\n",
  );
  const downloaded = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download SKILL.md", exact: true }).click();
  const file = await downloaded;
  expect(file.suggestedFilename()).toBe("SKILL.md");
  const path = await file.path();
  expect(path).not.toBeNull();
  expect(await readFile(path ?? "", "utf8")).toBe(await draft.inputValue());
});

test("saved reports preserve refresh and legend settings and compare calendar days", async ({
  page,
}) => {
  await fixture(page);
  const definition = {
    name: "Calendar activity",
    collection: "My reports",
    scope: "local",
    selection: { sources: ["local"], exclude_subagents: true },
    sql: "SELECT agent, count(*) FROM chats GROUP BY agent",
    parameters: {},
    period: { mode: "fixed", start: "2026-03-30", end: "2026-03-31" },
    time_zone: "Europe/Berlin",
    show_legend: false,
    refresh: "on_open",
    chart: {
      type: "bar",
      x: "agent",
      y: "conversations",
      color: "agent",
      title: "Calendar activity",
    },
  };
  const report = {
    id: "2".repeat(32),
    revision: 1,
    created_at: "2026-03-30T12:00:00Z",
    updated_at: "2026-03-30T12:00:00Z",
    definition,
    needs_refresh: false,
    result: {
      columns: [
        { name: "agent", type: "VARCHAR" },
        { name: "conversations", type: "BIGINT" },
      ],
      rows: [["codex", 2]],
      truncated: false,
      warnings: [],
      visualization: definition.chart,
      provenance: {
        sql: definition.sql,
        parameters: { from: "2026-03-30T00:00:00+02:00", to: "2026-03-31T00:00:00+02:00" },
        source_revision: "fixture-1",
        sources: [source],
        executed_at: "2026-03-31T12:00:00Z",
      },
    },
  };
  await page.route("**/api/insights/reports*", async (route) => {
    const request = route.request().postDataJSON();
    return route.fulfill({
      json: {
        reports: [{ ...report, definition: request.definition ?? definition }],
        deleted: null,
      },
    });
  });
  await page.goto("/#/insights?tab=saved");
  await page.getByRole("button", { name: /Calendar activity/ }).click();
  await expect(page.getByText("Europe/Berlin · Refresh on open", { exact: true })).toBeVisible();
  await expect(page.locator("figcaption")).toHaveCount(0);
  const compared = page.waitForRequest((request) => request.url().endsWith("/api/insights/query"));
  await page.getByRole("button", { name: "Compare previous period", exact: true }).click();
  const comparedQuery = (await compared).postDataJSON();
  expect(comparedQuery.selection).toEqual(definition.selection);
  expect(comparedQuery.parameters).toEqual({
    from: "2026-03-28T23:00:00.000Z",
    to: "2026-03-29T22:00:00.000Z",
  });
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await expect(page.getByRole("switch", { name: "Show chart legend" })).not.toBeChecked();
  await expect(page.getByRole("switch", { name: "Refresh when opening" })).toBeChecked();
  const saved = page.waitForRequest(
    (request) =>
      request.url().includes("/api/insights/reports") && request.postDataJSON().action === "save",
  );
  await page.getByRole("button", { name: "Save report", exact: true }).last().click();
  expect((await saved).postDataJSON().definition).toMatchObject({
    refresh: "on_open",
    show_legend: false,
    selection: definition.selection,
  });
});
