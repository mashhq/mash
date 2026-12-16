// The dashboard's visual baselines: one picture of each main page and of a
// few open menus, taken from the demo build and its made-up history, in every
// variant playwright.visual.config.ts lists. A page that drifts fails here.
//
// A picture is only worth comparing if nothing in it changes by itself, so:
// the clock is fixed (the demo dates its history from the browser's clock),
// motion and the caret are off, fonts and images have arrived, and what is
// not the dashboard's own is hidden (still.css) or masked.
import { fileURLToPath } from "node:url";
import { expect, type Locator, type Page, test } from "@playwright/test";

/** Friday evening, so the overview greets with "Good evening". */
const now = new Date("2026-11-20T19:30:00Z");

interface Shot {
  /** The picture's file name. */
  readonly name: string;
  readonly route: string;
  /** Text the page shows once it has loaded: the picture is of this page and not an error. */
  readonly shows: string | RegExp;
  /** What to open or type before the picture. */
  readonly prepare?: (page: Page) => Promise<void>;
}

const narrow = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 800;

/** Shows a chat from its top; a chat otherwise opens at its latest message. */
async function toChatTop(page: Page): Promise<void> {
  const first = page.getByRole("button", { name: "First message" });
  if (await first.isVisible()) await first.click();
  // Whichever element scrolls the transcript on this screen goes back to its start.
  await page
    .locator("[data-message]")
    .first()
    .evaluate((message) => {
      for (let parent = message.parentElement; parent; parent = parent.parentElement)
        parent.scrollTop = 0;
    });
}

/** Opens the "any agent" filter's menu; a phone folds the filters away first. */
async function openAgentFilter(page: Page): Promise<void> {
  const filters = page.getByRole("button", { name: "Filters", exact: true });
  if (await filters.isVisible()) await filters.click();
  await page.getByRole("button", { name: "any agent" }).click();
  await expect(page.getByRole("menu", { name: "any agent" })).toBeVisible();
}

/** Opens the viewing switcher: in the top bar, or in a phone's navigation drawer. */
async function openViewing(page: Page): Promise<void> {
  if (narrow(page)) await page.getByRole("button", { name: "Open navigation" }).click();
  await page.locator(".vw-b").filter({ visible: true }).click();
  await expect(page.getByRole("menu", { name: "Show history from" })).toBeVisible();
}

const shots: readonly Shot[] = [
  { name: "overview", route: "#/", shows: "Good evening" },
  { name: "your-month", route: "#/insights", shows: "Friction and fixes" },
  {
    name: "your-month-charts",
    route: "#/insights",
    shows: "Friction and fixes",
    // Each picture loads as it nears the screen; the map is pictured last.
    prepare: async (page) => {
      for (const [chart, drawn] of [
        [".month-activity", ".month-activity .plot svg"],
        [".month-map", ".month-map .stage[data-map-ready]"],
      ] as const) {
        await page.locator(chart).scrollIntoViewIfNeeded();
        await expect(page.locator(drawn).first()).toBeVisible();
      }
      await expect(page.getByRole("list", { name: "Map key" })).toBeVisible();
    },
  },
  {
    name: "insights-memory",
    route: "#/insights?tab=memory",
    shows: "What your memory holds",
    prepare: async (page) => {
      await expect(page.getByRole("img", { name: /^Records saved each week/ })).toBeVisible();
    },
  },
  { name: "insights", route: "#/insights?tab=overview", shows: "Conversations by week" },
  { name: "insights-explore", route: "#/insights?tab=explore", shows: "Build a query" },
  { name: "insights-usage", route: "#/insights?tab=usage", shows: "Prompts over time" },
  { name: "themes", route: "#/insights?tab=themes", shows: "What have I been working on?" },
  { name: "project-timeline", route: "#/insights?tab=timeline", shows: "Build timeline" },
  {
    name: "project-timeline-result",
    route: "#/insights?tab=timeline",
    shows: "Build timeline",
    prepare: async (page) => {
      await page.getByRole("button", { name: "Build timeline", exact: true }).click();
      await expect(
        page.getByRole("heading", { name: "Project timeline", exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Selection details" }).filter({ visible: true }),
      ).toBeVisible();
    },
  },
  {
    name: "themes-result",
    route: "#/insights?tab=themes",
    shows: "See themes",
    prepare: async (page) => {
      await page.getByRole("button", { name: "See themes", exact: true }).click();
      await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
      await expect(page.locator(".cloud-plot svg text").first()).toHaveText("tests");
      await expect(page.locator(".cloud-thumbnail svg")).toHaveCount(7);
    },
  },
  { name: "search", route: "#/search?q=checkout", shows: "Fix the flaky checkout test" },
  { name: "chats", route: "#/search", shows: "Every chat Mash has indexed" },
  {
    name: "chats-filter-open",
    route: "#/search",
    shows: "Every chat Mash has indexed",
    prepare: openAgentFilter,
  },
  {
    name: "chat",
    route: "#/chat/sign-in-tokens?node=laptop",
    shows: "Move sign-in to short-lived tokens",
    prepare: toChatTop,
  },
  {
    name: "chat-subagents",
    route: "#/chat/release-0-2?node=laptop",
    shows: "Ship the 0.2.0 release",
    prepare: toChatTop,
  },
  {
    name: "chat-trace",
    route: "#/chat/release-0-2?node=laptop&view=trace",
    shows: "Measured tool runtime accounts for",
  },
  {
    name: "chat-references",
    route: "#/chat/flaky-checkout-test?node=workstation",
    shows: "Committed as 8c41d07",
    // Beside the chat on a wide screen: the summary line opened to the list of what the chat touched.
    prepare: async (page) => {
      if (narrow(page)) return;
      await page.locator(".refs summary").click();
      await expect(page.locator(".refs .how").first()).toBeVisible();
    },
  },
  {
    name: "reference",
    route: `#/ref/pull_request/${encodeURIComponent("github.com/harbor-goods/storefront#214")}`,
    shows: "Pull request #214",
  },
  {
    name: "graph",
    route: "#/graph?kind=chat&in=laptop&key=sign-in-tokens",
    shows: "Choices about",
  },
  { name: "memory", route: "#/records", shows: "What your agents saved" },
  { name: "review", route: "#/records/review", shows: "What your agents could not settle alone" },
  {
    name: "review-progress",
    route: "#/records/review",
    shows: "What your agents could not settle alone",
    prepare: async (page) => {
      await page.getByRole("button", { name: "Keep", exact: true }).first().click();
      await expect(page.getByText("Kept. Agents on every machine will see it.")).toBeVisible();
    },
  },
  {
    name: "record",
    route: "#/record/record-sign-in-tokens?node=laptop",
    shows: "Revision history",
  },
  {
    name: "record-unconfirmed",
    route: "#/record/record-refund-cents",
    shows: "/mash:review-memory",
  },
  { name: "machines", route: "#/machines", shows: "21 chats on 3 machines" },
  { name: "machine", route: "#/machine/laptop", shows: "Agent setup" },
  { name: "agents", route: "#/agents", shows: "Agent setup on laptop" },
  { name: "agent", route: "#/agent/codex", shows: "Recent chats" },
  { name: "projects", route: "#/projects", shows: "5 projects across 21 chats" },
  {
    name: "project",
    route: `#/project?name=${encodeURIComponent("github.com/harbor-goods/storefront")}`,
    shows: "Also known as",
  },
  { name: "services", route: "#/services", shows: "How your services connect" },
  { name: "settings", route: "#/settings", shows: "Agent histories" },
  { name: "tools", route: "#/console", shows: "Tool explorer" },
  { name: "export", route: "#/export", shows: "Export chats" },
  { name: "fleet", route: "#/fleet", shows: "Fleet manager" },
  { name: "history", route: "#/history", shows: "Viewing history" },
  { name: "setup-review", route: "#/setup", shows: "Step 4 of 4" },
  { name: "quick-empty", route: "#/quick", shows: "Suggestions" },
  {
    name: "quick-typed",
    route: "#/quick",
    shows: "Suggestions",
    prepare: async (page) => {
      await page.getByPlaceholder("Search Mash").fill("checkout");
      await expect(page.getByText("Fix the flaky checkout test").first()).toBeVisible();
    },
  },
  {
    name: "viewing-open",
    route: "#/",
    shows: "Good evening",
    prepare: openViewing,
  },
  {
    name: "mashy-open",
    route: "#/",
    shows: "Good evening",
    prepare: async (page) => {
      await page.getByRole("button", { name: "Open Mashy" }).click();
      await expect(page.locator("#mashy")).toBeVisible();
    },
  },
];

/** Build and contract hashes change with every release, for no visible reason. */
function variable(page: Page): Locator[] {
  return [page.getByText(/^(build|contract) [0-9a-f]{6,}$/)];
}

/** The picture's stylesheet (still.css), which takes the demo's banner out and moves the page up. */
const still = fileURLToPath(new URL("./still.css", import.meta.url));

/**
 * Waits for what arrives after the page: its fonts, its pictures and its late
 * requests, and for the end of any scroll it made, which tucks Mashy's circle
 * away on a phone until the page rests. On a phone the circle also tucks
 * while it rests over a control, which depends on where the page's parts
 * finally lie: the picture's own stylesheet is applied first, so the page is
 * laid out as it will be pictured, and the circle's check is waited for.
 */
async function settle(page: Page): Promise<void> {
  await page.waitForLoadState("networkidle");
  await page.addStyleTag({ path: still });
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.images].map((image) => image.decode().catch(() => undefined)));
    // Two frames: a change of layout has been seen by then, and its check is due.
    for (const _ of [1, 2]) await new Promise((done) => requestAnimationFrame(done));
  });
  await page.waitForFunction(() => {
    const root = document.documentElement.dataset;
    const circle = document.getElementById("mashy-fab");
    return root.scrolling === undefined && (!circle || root.coveringChecked !== undefined);
  });
}

for (const shot of shots) {
  test(shot.name, async ({ page }) => {
    await page.clock.setFixedTime(now);
    await page.goto(shot.route);
    await expect(page.getByText(shot.shows).filter({ visible: true }).first()).toBeVisible();
    await settle(page);
    await shot.prepare?.(page);
    await settle(page);
    // Wherever the last click left it, the pointer rests on nothing: no hover, no tooltip.
    await page.mouse.move(0, 0);
    await expect(page).toHaveScreenshot(`${shot.name}.png`, { mask: variable(page) });
  });
}
