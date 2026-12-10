import { expect, type Page, test } from "@playwright/test";
import { reflectionContext, reflectionWriteup } from "../src/demo/reflection";

// "Your month" against a mocked dashboard: the route answers per DESIGN's
// contract, and Mashy's write route does not exist yet (404).
async function serve(
  page: Page,
  answer: (period: { start: string; end: string; time_zone: string }) => {
    status: number;
    json: unknown;
  },
): Promise<void> {
  await page.route("**/api/**", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/insights/status")
      return route.fulfill({ json: { available: true, message: "Ready" } });
    if (url.pathname === "/api/assistant")
      return route.fulfill({ json: { enabled: true, model: "fixture-model" } });
    if (url.pathname === "/api/insights/reflection") {
      const period = {
        start: url.searchParams.get("start") ?? "",
        end: url.searchParams.get("end") ?? "",
        time_zone: url.searchParams.get("tz") ?? "",
      };
      const { status, json } = answer(period);
      return route.fulfill({ status, json });
    }
    if (url.pathname === "/api/insights/reflection/generate")
      return route.fulfill({
        status: 502,
        json: {
          error: {
            kind: "invalid_writeup",
            message:
              "Mashy's reflection did not pass Mash's checks: topics[0].chats[0]: not a chat in this period",
          },
        },
      });
    if (url.pathname === "/api/session")
      return route.fulfill({ json: { required: false, signed_in: false } });
    if (url.pathname === "/api/setup") return route.fulfill({ status: 404 });
    if (url.pathname === "/api/chats")
      return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
    if (url.pathname === "/api/services/fleet")
      return route.fulfill({ json: { enabled: false, revision: null, actions: [], services: [] } });
    return route.fulfill({ json: {} });
  });
}

test("Insights opens on a written month whose claims link to their messages", async ({ page }) => {
  await serve(page, (period) => ({
    status: 200,
    json: {
      context: reflectionContext(period),
      writeup: reflectionWriteup(period),
      writeup_state: "current",
      stale_reason: null,
      saved_at: period.end,
    },
  }));
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible();
  const nav = page.getByRole("navigation", { name: "Insights pages" });
  await expect(nav.getByRole("link", { name: "Your month" })).toHaveAttribute(
    "aria-current",
    "page",
  );
  // One row of pages, Your month first, with no group label.
  await expect(nav.getByRole("link")).toHaveCount(7);
  await expect(nav.getByRole("link").first()).toHaveText("Your month");
  await expect(nav.getByText("Advanced")).toHaveCount(0);
  await page.getByRole("button", { name: /You keep agents to the part of a plan/ }).click();
  await expect(page.getByRole("link", { name: /Cut staging database costs/ })).toHaveAttribute(
    "href",
    /#\/chat\/staging-database-costs\?node=build-box&message=staging-database-costs-2/,
  );
  await page.getByRole("button", { name: "Add to AGENTS.md" }).click();
  const sheet = page.getByRole("dialog");
  await expect(sheet.getByRole("link", { name: "Hand to Claude Code" })).toHaveAttribute(
    "href",
    /^claude:\/\/.*mobile-app%2FAGENTS\.md/,
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await page.keyboard.press("Escape");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test("an unwritten month offers Mashy and says plainly when its writeup is refused", async ({
  page,
}) => {
  await serve(page, (period) => ({
    status: 200,
    json: {
      context: reflectionContext(period),
      writeup: null,
      writeup_state: "none",
      stale_reason: null,
      saved_at: null,
    },
  }));
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /is not written yet/ })).toBeVisible();
  await expect(page.getByRole("link", { name: "Write with Codex" })).toHaveAttribute(
    "href",
    /^codex:\/\/.*%2Fmash%3Areflect/,
  );
  await page.getByRole("button", { name: "Generate with Mashy" }).click();
  await expect(page.getByRole("alert")).toContainText("did not pass Mash's checks");
});

test("without the Insights runtime the page counts what SQL can and says how to install it", async ({
  page,
}) => {
  await serve(page, () => ({
    status: 503,
    json: {
      error: {
        kind: "configuration",
        message: "This Mash server has no Mash Insights runtime running.",
        recommended_action: "insights install",
        retryable: false,
      },
    },
  }));
  await page.goto("/#/insights");
  await expect(
    page.getByRole("heading", { name: "Install Insights to reflect on your month" }),
  ).toBeVisible();
  await expect(
    page.getByText("This Mash server has no Mash Insights runtime running."),
  ).toBeVisible();
  await expect(page.getByText("mash insights install", { exact: true })).toBeVisible();
});

test("another failure is shown as one, not as a missing runtime", async ({ page }) => {
  await serve(page, () => ({
    status: 500,
    json: { error: { kind: "internal", message: "Something broke.", retryable: false } },
  }));
  await page.goto("/#/insights");
  await expect(page.getByText("Could not read your month")).toBeVisible();
  await expect(page.getByRole("heading", { name: /Install Insights/ })).toHaveCount(0);
});

test("old report links still open the overview", async ({ page }) => {
  await serve(page, () => ({ status: 500, json: { error: { message: "unused" } } }));
  await page.goto("/#/insights?report=open-questions");
  await expect(
    page
      .getByRole("navigation", { name: "Insights pages" })
      .getByRole("link", { name: "Overview" }),
  ).toHaveAttribute("aria-current", "page");
});
