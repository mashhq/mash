import { expect, type Page } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { route, test } from "./routes";
import { documentLoads, followRail, rail } from "./shell";

// The "Needs you" queue: the Memory page says when something waits, the queue
// groups it by why, and each item's one action copies a prompt for the
// reader's agent. Nothing is written.

const entry = (id: string, node: string, statement: string, stale = false) => {
  const record = recordFixture(id, "decision");
  const [revision] = record.revisions;
  return {
    agent: "codex",
    valid_from: 1_690_000_000_000,
    record: {
      ...record,
      node_id: node,
      revisions: [
        { ...revision, evidence_current: !stale, body: { ...revision?.body, statement } },
      ],
    },
  };
};
const items = [
  {
    reason: "conflict",
    since: 1_700_000_000_000,
    records: [
      entry("rec_a3", "local", "Cache search results for ten minutes"),
      entry("rec_b7", "local", "Never cache search results"),
    ],
  },
  {
    reason: "unconfirmed",
    since: 1_700_000_000_000,
    records: [entry("rec_c1", "desktop", "Retry three times before alerting")],
  },
  {
    reason: "source_changed",
    since: 1_700_000_000_000,
    records: [entry("rec_d4", "local", "Cap requests at 100 a minute", true)],
  },
];

/** Answers the dashboard's reads; `waiting` is what the queue holds. */
async function dashboard(page: Page, waiting: typeof items, writes: string[]): Promise<void> {
  await route(page, "**/api/**", (fulfilled, request) => {
    const url = new URL(request.url());
    if (request.method() !== "GET") writes.push(url.pathname);
    if (url.pathname === "/api/records/queue")
      return fulfilled.fulfill({
        json: {
          items: url.searchParams.has("count") ? [] : waiting,
          total: waiting.length,
          queue_revision: "fixture",
        },
      });
    if (url.pathname === "/api/records")
      return fulfilled.fulfill({ json: { records: [recordFixture()], next_offset: null } });
    if (url.pathname === "/api/record")
      return fulfilled.fulfill({ json: recordFixture("rec_c1", "decision") });
    if (url.pathname === "/api/services/access")
      return fulfilled.fulfill({ json: { authentication_required: false, local_node: "local" } });
    return fulfilled.fulfill({ json: { local_node: "local", chats: [], truncated: false } });
  });
}

test("what waits is counted on Memory, grouped by why, and copied as a prompt for the agent", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const writes: string[] = [];
  await dashboard(page, items, writes);
  const documents = documentLoads(page);
  await page.goto("/");
  await followRail(page, "Memory");
  // The rail marks Memory without renaming its link.
  await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toContainText("3");
  const main = page.getByRole("main");
  await expect(main.getByText("3 need you")).toBeVisible();
  await main.getByRole("link", { name: "Review" }).click();
  await expect(page).toHaveURL(/#\/records\/review$/);
  await expect(page.getByRole("heading", { name: "Needs you", level: 1 })).toBeVisible();
  for (const section of ["Conflict", "Unconfirmed", "Source changed"])
    await expect(page.getByRole("region", { name: new RegExp(`^${section}`) })).toBeVisible();
  // Reasons the service did not give have no section.
  await expect(page.getByRole("heading", { name: /Not asked for/ })).toHaveCount(0);

  // A conflict shows both memories and copies one prompt naming both.
  const conflict = page.getByRole("article", { name: "Conflict" });
  await expect(conflict.getByRole("heading", { level: 3 })).toHaveCount(2);
  await conflict.getByRole("button", { name: "Review with my agent" }).click();
  await expect(conflict.getByRole("status")).toContainText("Copied");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    "/mash:review-memory rec_a3 rec_b7 (conflict: keep one)",
  );
  // A memory saved on another machine says where to run the prompt.
  const unconfirmed = page.getByRole("article", { name: "Unconfirmed" });
  await expect(unconfirmed.getByRole("status")).toContainText("Saved on desktop");
  await unconfirmed.getByRole("button", { name: "Review with my agent" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toContain(
    "rec_c1 (unconfirmed: keep, fix or withdraw; saved on desktop: run this there)",
  );
  await expect(
    page.getByRole("article", { name: "Source changed" }).getByRole("button"),
  ).toHaveText("Fix with my agent");

  // A queued memory opens its own page, and nothing was written on the way.
  await unconfirmed.getByRole("link", { name: "Retry three times before alerting" }).click();
  await expect(page).toHaveURL(/#\/record\/rec_c1\?/);
  expect(writes).toEqual([]);
  expect(documents()).toBe(1);
});

test("a memory that needs nothing says so in one line and marks nothing", async ({ page }) => {
  await dashboard(page, [], []);
  await page.goto("/#/records");
  await expect(page.getByRole("heading", { name: "Memory", exact: true })).toBeVisible();
  await expect(page.getByText(/need you|needs you/)).toHaveCount(0);
  await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toHaveText("Memory");
  await page.goto("/#/records/review");
  await expect(page.getByText("Memory needs nothing from you.")).toBeVisible();
  await expect(page.getByRole("article")).toHaveCount(0);
});
