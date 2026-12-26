import { expect, type Page } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { route, test } from "./routes";
import { documentLoads, followRail, rail } from "./shell";

// The "Needs you" queue: the Memory page says when something waits and the
// queue groups it by why. Where the dashboard takes reviews, an item's
// buttons record the reader's decision about the memory as shown, one request
// a click; where it takes none, the one action copies a prompt for the
// reader's agent and nothing is written.

const entry = (id: string, node: string, statement: string, actions: string[], stale = false) => {
  const record = recordFixture(id, "decision");
  const [revision] = record.revisions;
  return {
    agent: "codex",
    valid_from: 1_690_000_000_000,
    actions,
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
      entry("rec_a3", "local", "Cache search results for ten minutes", ["holds", "both_hold"]),
      entry("rec_b7", "local", "Never cache search results", ["holds", "both_hold"]),
    ],
  },
  {
    reason: "unconfirmed",
    since: 1_700_000_000_000,
    records: [
      entry("rec_c1", "desktop", "Retry three times before alerting", ["keep", "withdraw"]),
    ],
  },
  {
    reason: "source_changed",
    since: 1_700_000_000_000,
    records: [entry("rec_d4", "local", "Cap requests at 100 a minute", ["withdraw"], true)],
  },
];

type Sent = {
  operation_id: string;
  record: { node_id: string; id: string; revision: number };
  action: string;
  related: { id: string; revision: number } | null;
  queue_revision: string;
};
/** What the stand-in for `mash dash` holds and was sent. */
interface Service {
  waiting: typeof items;
  reviewable: boolean;
  /** Every request that was not a read. */
  writes: string[];
  reviews: Sent[];
  /** The status the next reviews are answered with, in order; 200 after. */
  answers: number[];
}
const service = (waiting: typeof items, reviewable: boolean): Service => ({
  waiting: [...waiting],
  reviewable,
  writes: [],
  reviews: [],
  answers: [],
});
const revision = (state: Service) =>
  `fixture-${state.waiting.map((item) => item.records[0]?.record.id).join("-")}`;

/** Answers the dashboard as `mash dash` would: a review takes its item out. */
async function dashboard(page: Page, state: Service): Promise<void> {
  const kept = new Set<string>();
  await route(page, "**/api/**", (fulfilled, request) => {
    const url = new URL(request.url());
    if (request.method() !== "GET") state.writes.push(url.pathname);
    if (url.pathname === "/api/records/review") {
      const sent = request.postDataJSON() as Sent;
      state.reviews.push(sent);
      const status = state.answers.shift() ?? 200;
      if (status === 0) return fulfilled.abort();
      if (status !== 200 || sent.queue_revision !== revision(state))
        return fulfilled.fulfill({
          status: status === 200 ? 409 : status,
          json: { error: { kind: "conflict", message: "changed", retryable: false } },
        });
      const ids = [sent.record.id, sent.related?.id];
      state.waiting = state.waiting.filter(
        (item) => !item.records.some(({ record }) => ids.includes(record.id)),
      );
      if (sent.action === "keep") kept.add(sent.record.id);
      return fulfilled.fulfill({
        json: { record_id: sent.record.id, revision: 1, related: sent.related, reused: false },
      });
    }
    if (url.pathname === "/api/records/queue")
      return fulfilled.fulfill({
        json: {
          items: url.searchParams.has("count") ? [] : state.waiting,
          total: state.waiting.length,
          queue_revision: revision(state),
          reviewable: state.reviewable,
        },
      });
    if (url.pathname === "/api/records")
      return fulfilled.fulfill({ json: { records: [recordFixture()], next_offset: null } });
    if (url.pathname === "/api/record") {
      const id = url.searchParams.get("id") ?? "rec_c1";
      const reviews = [
        {
          action: "keep",
          reviewed_at: Date.UTC(2026, 11, 11, 12),
          via: "dashboard",
          reviewer_node: "local",
        },
      ];
      return fulfilled.fulfill({
        json: { ...recordFixture(id, "decision"), ...(kept.has(id) ? { reviews } : {}) },
      });
    }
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
  // A dashboard that takes no review: the prompt is each item's one action.
  const state = service(items, false);
  await dashboard(page, state);
  const documents = documentLoads(page);
  await page.goto("/");
  await followRail(page, "Memory");
  // The Memory count lives on the page and its rail link is icon-only.
  await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toHaveText("");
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
  expect(state.writes).toEqual([]);
  expect(documents()).toBe(1);
});

test("a review is one request for the memory as shown, and takes its item out", async ({
  page,
  context,
}) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const state = service(items, true);
  await dashboard(page, state);
  await page.goto("/#/records/review");
  const unconfirmed = page.getByRole("article", { name: "Unconfirmed" });
  const outcome = page.getByRole("main").locator("header").getByRole("status");
  // The prompt stays beside the buttons, and Forget is only ever a prompt.
  await expect(unconfirmed.getByRole("button", { name: "Review with my agent" })).toBeVisible();
  await unconfirmed.getByRole("button", { name: "Forget" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    "/mash:forget the memory rec_c1 (saved on desktop: run this there)",
  );
  expect(state.writes).toEqual([]);

  // An unknown outcome changes nothing on the page and is never sent again
  // by itself; trying again repeats the same operation.
  state.answers.push(0);
  await unconfirmed.getByRole("button", { name: "Keep" }).click();
  await expect(unconfirmed.getByRole("status")).toHaveText("Not changed. Try again.");
  expect(state.reviews).toHaveLength(1);
  await unconfirmed.getByRole("button", { name: "Keep" }).click();
  await expect(outcome).toHaveText("Kept. Agents on every machine will see it.");
  await expect(unconfirmed).toHaveCount(0);
  expect(state.reviews).toHaveLength(2);
  expect(state.reviews[1]).toEqual({
    operation_id: state.reviews[0]?.operation_id,
    record: { node_id: "desktop", id: "rec_c1", revision: 1 },
    action: "keep",
    related: null,
    queue_revision: "fixture-rec_a3-rec_c1-rec_d4",
  });
  await expect(
    page.getByRole("main").getByRole("article", { name: /Conflict|Source changed/ }),
  ).toHaveCount(2);

  // Withdrawing asks first, and cancelling sends nothing.
  const changed = page.getByRole("article", { name: "Source changed" });
  await expect(changed.getByRole("button", { name: "Keep" })).toHaveCount(0);
  await changed.getByRole("button", { name: "Withdraw" }).click();
  const asking = page.getByRole("dialog", { name: "Withdraw this memory?" });
  await expect(asking).toContainText("Cap requests at 100 a minute");
  await asking.getByRole("button", { name: "Cancel" }).click();
  await expect(asking).toHaveCount(0);
  expect(state.reviews).toHaveLength(2);

  // A page that is out of date is told so, reread, and sends nothing more.
  const conflict = page.getByRole("article", { name: "Conflict" });
  state.waiting = state.waiting.filter((item) => item.reason !== "source_changed");
  await conflict.getByRole("button", { name: "Both hold" }).click();
  await expect(conflict.getByRole("status")).toContainText("this list had changed");
  await expect(changed).toHaveCount(0);
  expect(state.reviews).toHaveLength(3);

  // "This one holds" names the memory that leaves, then settles the pair.
  await conflict.getByRole("button", { name: "This one holds" }).nth(1).click();
  const holds = page.getByRole("dialog", { name: "This one holds?" });
  await expect(holds).toContainText("Cache search results for ten minutes");
  await holds.getByRole("button", { name: "This one holds" }).click();
  await expect(outcome).toHaveText("Settled. The other memory is withdrawn.");
  expect(state.reviews[3]).toMatchObject({
    record: { node_id: "local", id: "rec_b7", revision: 1 },
    action: "holds",
    related: { id: "rec_a3", revision: 1 },
    queue_revision: "fixture-rec_a3",
  });
  await expect(page.getByText("Memory needs nothing from you.")).toBeVisible();
  expect(state.writes).toEqual(Array(4).fill("/api/records/review"));

  // The memory's own page says what was decided, when and from where.
  await page.goto("/#/record/rec_c1?node=desktop");
  await expect(page.getByText(/^Kept on Dec 11 from the dashboard$/)).toBeVisible();
});

test("a memory that needs nothing says so in one line and marks nothing", async ({ page }) => {
  await dashboard(page, service([], true));
  await page.goto("/#/records");
  await expect(page.getByRole("heading", { name: "Memory", exact: true })).toBeVisible();
  await expect(page.getByText(/need you|needs you/)).toHaveCount(0);
  await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toHaveText("");
  await page.goto("/#/records/review");
  await expect(page.getByText("Memory needs nothing from you.")).toBeVisible();
  await expect(page.getByRole("article")).toHaveCount(0);
});
