import { expect, type Page, type Route } from "@playwright/test";
import { endRouting, route, test } from "./routes";

// The Insights Memory tab, a memory's read line and Your month's "What
// agents leaned on", against the demo's made-up memory: its records, the
// reads a usage log would hold of them and a few recalls that found nothing.

interface Served {
  /** The usage log as record reads describe it; the demo's when absent. */
  readonly log?: { readonly recording: boolean; readonly since: number | null };
}

/** Answers every request from the demo's history, with `served` in place of its usage log. */
async function fixture(page: Page, served: Served = {}): Promise<void> {
  await route(page, "**/api/**", async (route) => {
    // The dev server reloads the page once when it first meets a new
    // dependency; a request cut off by that is asked again by the new page.
    try {
      await serve(page, route, served);
    } catch (error) {
      if (!String(error).includes("Execution context was destroyed")) throw error;
      await route.abort().catch(() => {});
    }
  });
}

async function serve(page: Page, route: Route, served: Served): Promise<void> {
  const request = route.request();
  const url = new URL(request.url());
  const quiet = served.log?.since === null;
  if (url.pathname === "/api/events") return route.abort();
  if (request.method() === "POST") {
    const body = request.postDataJSON();
    // A log with nothing in it has no reads and no empty recalls.
    const none =
      quiet && typeof body.sql === "string" && /FROM memory_(reads|misses)/.test(body.sql);
    const answer = await page.evaluate(
      async ({ path, body }) => {
        const fixturePath = "/src/demo/insights.ts";
        const { insightDemo } = await import(/* @vite-ignore */ fixturePath);
        return insightDemo(path, body, Date.now());
      },
      { path: url.pathname, body },
    );
    return route.fulfill({
      status: answer.status,
      json: none ? { ...answer.body, rows: [] } : answer.body,
    });
  }
  const answer = await page.evaluate(
    async ({ url, method }) => {
      const fixturePath = "/src/demo/backend.ts";
      const { respond } = await import(/* @vite-ignore */ fixturePath);
      return respond(url, method, Date.now());
    },
    { url: request.url(), method: request.method() },
  );
  const log = served.log;
  if (!log) return route.fulfill({ status: answer.status, json: answer.body });
  const reads = { asked: 0, injected: 0, last_asked_at: null, agents: [], ...log };
  if (url.pathname === "/api/record") return route.fulfill({ json: { ...answer.body, reads } });
  if (url.pathname === "/api/records" && url.searchParams.get("reads") === "true")
    return route.fulfill({
      json: {
        ...answer.body,
        records: answer.body.records.map((record: object) => ({ ...record, reads })),
      },
    });
  return route.fulfill({ status: answer.status, json: answer.body });
}

const panel = (page: Page, name: string) => page.getByRole("region", { name, exact: true });

test("the memory tab draws what memory holds and each mark opens its records", async ({
  page,
}, testInfo) => {
  await fixture(page);
  await page.goto("/#/insights?tab=memory");
  await expect(page.getByRole("heading", { name: "What your memory holds" })).toBeVisible();
  await expect(
    page.getByRole("navigation", { name: "Insights pages" }).getByRole("link", { name: "Memory" }),
  ).toHaveAttribute("aria-current", "page");
  // The usage log's reach is said once, with the date it counts from.
  await expect(page.getByRole("note")).toContainText(/Counted since .+ the oldest read/);

  const saved = panel(page, "Saved each week");
  await expect(saved).toContainText("6 records saved since");
  // The charts' drawing code is loaded when the first one is drawn.
  await expect(saved.getByRole("img", { name: "Records saved each week, by project" })).toBeVisible(
    { timeout: 20_000 },
  );
  await saved.getByRole("radio", { name: "Kind" }).click();
  await expect(saved.getByRole("img", { name: "Records saved each week, by kind" })).toBeVisible();
  await saved.getByText("Inspect chart values", { exact: true }).click();
  await saved
    .getByRole("button", { name: /, preference, 1$/ })
    .first()
    .click();
  await expect(saved.getByRole("region", { name: /^Saved in the week of / })).toBeVisible();

  // What agents asked for: the most asked record, by the agents that asked.
  const asked = panel(page, "What agents asked for");
  await expect(asked.getByRole("img", { name: /asked for, by agent/ })).toBeVisible();
  await expect(asked).toContainText("unasked 56 times");
  await asked.getByText("Inspect chart values", { exact: true }).click();
  await asked.getByRole("button", { name: /, codex, 8$/ }).click();
  const behind = asked.getByRole("region", { name: "The record behind this bar" });
  await expect(behind).toContainText("Never take a write lock on the orders table");
  await expect(behind).toContainText(
    "Asked for 14 times by Codex (8), Claude Code (5), OpenCode (1)",
  );
  // The records nobody asked for are one line until opened.
  await asked.getByRole("button", { name: /Never asked for/ }).click();
  await expect(
    asked.getByRole("region", { name: "Never asked for" }).getByRole("link"),
  ).toHaveCount(2);

  const age = panel(page, "Since an agent last asked");
  await expect(age).toContainText("6 records in use");
  await expect(age).toContainText("A record is called quiet once the log covers 90 days.");
  await age.getByText("Inspect chart values", { exact: true }).click();
  await age.getByRole("button", { name: /^Asked for in the last 30 days,/ }).click();
  await expect(
    age.getByRole("region", { name: "Asked for in the last 30 days" }).getByRole("link"),
  ).toHaveCount(4);

  await page.screenshot({ path: testInfo.outputPath("memory-tab.png"), fullPage: true });
  const misses = panel(page, "Recalls that came back empty");
  await expect(misses).toContainText("5 times an agent");
  await misses.getByText("Inspect chart values", { exact: true }).click();
  await misses.getByRole("button", { name: /^mobile-app, Mash's plugin looked, 3$/ }).click();
  const recalls = misses.getByRole("region", { name: "Recalls that found nothing in mobile-app" });
  await expect(recalls.getByRole("listitem")).toHaveCount(4);
  await expect(recalls.getByRole("link", { name: "Open the chat" }).first()).toHaveAttribute(
    "href",
    /#\/chat\//,
  );

  // A mark's record opens its own page, which says how often it was asked for.
  await asked.getByRole("button", { name: /, codex, 8$/ }).click();
  await behind.getByRole("link").click();
  await expect(page).toHaveURL(/#\/record\/record-orders-lock/);
  await expect(page.locator("[data-reads='asked']")).toContainText(
    /Asked for 14 times, last on .+, by Claude Code, Codex and OpenCode\. Mash's plugin showed it to an agent unasked 30 times\./,
  );
  await page.screenshot({ path: testInfo.outputPath("record.png"), fullPage: true });
  await endRouting(page);
});

test("a record nobody asked for says since when", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/record/record-brand-orange?node=laptop&back=%23%2Frecords");
  await expect(page.locator("[data-reads='never']")).toContainText(
    /Never asked for since .+, the oldest read the usage log holds\./,
  );
  await endRouting(page);
});

test("a server that keeps no usage log says so instead of counting zero", async ({ page }) => {
  await fixture(page, { log: { recording: false, since: null } });
  await page.goto("/#/insights?tab=memory");
  await expect(panel(page, "Saved each week")).toBeVisible();
  await expect(page.getByRole("status").filter({ hasText: "No usage log" })).toContainText(
    "Mash is not keeping a usage log on this server",
  );
  for (const name of ["What agents asked for", "Since an agent last asked"])
    await expect(panel(page, name)).toHaveCount(0);
  await expect(page.getByText("Recalls that came back empty")).toHaveCount(0);

  await page.goto("/#/record/record-orders-lock?node=build-box&back=%23%2Frecords");
  await expect(page.locator("[data-reads='unknown']")).toContainText(
    "Mash is not keeping a usage log on this server",
  );
  await endRouting(page);
});

test("a usage log with nothing in it yet counts from now on", async ({ page }) => {
  await fixture(page, { log: { recording: true, since: null } });
  await page.goto("/#/insights?tab=memory");
  await expect(page.getByRole("note")).toContainText("The usage log holds no read yet");
  await expect(panel(page, "What agents asked for")).toContainText(
    "No agent has asked for a record yet.",
  );
  await expect(
    page.getByRole("status").filter({ hasText: "Recalls that came back empty" }),
  ).toContainText("None");
  await endRouting(page);
});

test("your month names the memory agents leaned on", async ({ page }) => {
  await fixture(page);
  await page.goto("/#/insights");
  const leaned = panel(page, "What agents leaned on");
  await expect(leaned.getByRole("listitem")).toHaveCount(3);
  await expect(leaned.getByRole("listitem").first()).toContainText(
    "Asked for 14 times by Claude Code, Codex, OpenCode",
  );
  await expect(leaned.getByRole("link", { name: "Open the memory" }).first()).toHaveAttribute(
    "href",
    /#\/record\/record-orders-lock/,
  );
  await endRouting(page);
});
