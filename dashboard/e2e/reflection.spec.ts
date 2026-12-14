import { expect, type Page, test } from "@playwright/test";
import { reflectionContext } from "../src/demo/reflection";
import { reflectionWriteup } from "../src/demo/reflectionWriteup";
import { reportPage } from "../src/demo/reportPage";
import type { Wire } from "../src/lib/routes";
import { dayOf, zoneMidnight } from "../src/lib/zoneDays";

// "Your month" against a mocked dashboard: the read answers per DESIGN's
// contract, and the write route answers as `mash dash` does, at once.
type Period = { start: string; end: string; time_zone: string };
interface Served {
  readonly answer: (period: Period) => { status: number; json: unknown };
  /** Whether Mashy is set up. */
  readonly mashy?: boolean;
  /** What the write route answers. */
  readonly write?: () => { status: number; json: unknown };
  /** What the writing-status route answers; no writing by default. */
  readonly writing?: () => Wire["ReportSectionWriting"];
  /** The home time zone the machine's configuration names; the settings page may change it. */
  readonly zone?: { name: string };
}

/** What the settings page needs to show and save the home zone. */
const settingsOf = (zone: string) => ({
  path: "/fixture/config.toml",
  revision: zone,
  editable: true,
  agents: { codex: { indexed: true, roots: ["/fixture/codex"] } },
  since_days: null,
  server: null,
  memory_capture: true,
  hide_credentials: { output: true, publication: true },
  home_time_zone: { time_zone: zone, source: "configured" },
});
const status = {
  ready: true,
  server: null,
  history: null,
  uploads: null,
  upload_error: null,
  configuration: {
    path: "/fixture/config.toml",
    loaded: true,
    providers: { codex: { roots: ["/fixture/codex"] } },
    index: { since_days: null },
    records: { enabled: true },
    redaction: { output: true, publication: true },
  },
};

/** Every POST the page sends to the write route, by period start. */
async function serve(page: Page, served: Served): Promise<string[]> {
  const writes: string[] = [];
  let latestWriting: Wire["ReportSectionWriting"] = { state: "idle" };
  const { answer, mashy = true, write, writing, zone = { name: "Europe/Berlin" } } = served;
  await page.route("**/api/**", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/insights/time-zone")
      return route.fulfill({ json: { time_zone: zone.name, source: "configured" } });
    if (url.pathname === "/api/services/settings") {
      if (route.request().method() === "POST") zone.name = route.request().postDataJSON().time_zone;
      return route.fulfill({ json: settingsOf(zone.name) });
    }
    if (url.pathname === "/api/status") return route.fulfill({ json: status });
    if (url.pathname === "/api/insights/status")
      return route.fulfill({ json: { available: true, message: "Ready" } });
    if (url.pathname === "/api/assistant")
      return route.fulfill({ json: { enabled: mashy, model: mashy ? "fixture-model" : null } });
    if (url.pathname === "/api/insights/documents/month") {
      const preset = route.request().postDataJSON() as Wire["ReportMonthPreset"];
      const [year, month] = preset.month.split("-").map(Number);
      if (year === undefined || month === undefined) throw new Error("Missing fixture month.");
      const period = {
        start: new Date(zoneMidnight(year, month - 1, 1, preset.time_zone)).toISOString(),
        end: new Date(zoneMidnight(year, month, 1, preset.time_zone)).toISOString(),
        time_zone: preset.time_zone,
      };
      const { status, json } = answer(period);
      return route.fulfill({ status, json });
    }
    if (url.pathname === "/api/insights/documents/month/writing") {
      latestWriting = writing?.() ?? latestWriting;
      return route.fulfill({ json: latestWriting });
    }
    if (url.pathname === "/api/insights/documents/writing")
      return route.fulfill({
        json:
          route.request().postDataJSON().section_id === "summary" &&
          latestWriting.state === "failed"
            ? latestWriting
            : { state: "idle" },
      });
    if (
      url.pathname === "/api/insights/documents/month/generate" ||
      url.pathname === "/api/insights/documents/generate"
    ) {
      const body = route.request().postDataJSON();
      writes.push(body.month ?? body.section_id);
      latestWriting = {
        state: "writing",
        attempt: "a".repeat(32),
        started_at: new Date().toISOString(),
      };
      const { status, json } = write?.() ?? {
        status: 200,
        json: latestWriting,
      };
      return route.fulfill({ status, json });
    }
    if (url.pathname === "/api/session")
      return route.fulfill({ json: { required: false, signed_in: false } });
    if (url.pathname === "/api/setup") return route.fulfill({ status: 404 });
    if (url.pathname === "/api/chats")
      return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
    if (url.pathname === "/api/services/fleet")
      return route.fulfill({ json: { enabled: false, revision: null, actions: [], services: [] } });
    return route.fulfill({ json: {} });
  });
  return writes;
}

const month = (period: Period, state: "none" | "current" | "stale") => ({
  status: 200,
  json: reportPage(
    reflectionContext(period),
    state === "none" ? null : reflectionWriteup(period),
    {
      month: dayOf(Date.parse(period.start), period.time_zone),
      time_zone: period.time_zone,
    },
    state === "stale" ? "stale" : "current",
  ),
});

test("script drafts are highlighted on a phone and copy the original text", async ({ page }) => {
  const script = `#!/usr/bin/env sh\nset -eu\n# Count lines\nroot="\${1:-.}"\ntokei "$root"\n`;
  await serve(page, {
    answer: (period) => {
      const response = month(period, "current");
      const content = response.json.data.sections.find((section) => section.kind === "automations")
        ?.result?.saved.content;
      for (const item of content?.kind === "automations" ? content.automations : []) {
        item.automation = {
          kind: "script",
          title: "Count lines",
          detail: "A shell script",
          draft: script,
        };
      }
      return response;
    },
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("/#/insights");
  const code = page.locator('pre[data-highlight="shellscript"]');
  await code.scrollIntoViewIfNeeded();
  await expect(code.locator("span[style]").first()).toBeVisible();
  expect(await code.textContent()).toBe(script);
  expect(
    await code
      .locator("span[style]")
      .evaluateAll((spans) => new Set(spans.map((span) => getComputedStyle(span).color)).size),
  ).toBeGreaterThan(1);
  await page.getByRole("button", { name: "Copy draft" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(script);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: test.info().outputPath("highlighted-draft-phone.png") });
});

test("loading text shimmers and respects reduced motion", async ({ page }) => {
  await serve(page, { answer: (period) => month(period, "current") });
  let release = () => {};
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/api/insights/documents/month", async (route) => {
    await pending;
    await route.fulfill({ status: 503, json: {} });
  });
  try {
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.goto("/#/insights");
    const bar = page.getByRole("status", { name: "Loading", exact: true }).locator(".sk").first();
    await expect(bar).toBeVisible();
    const transform = () => bar.evaluate((node) => getComputedStyle(node, "::after").transform);
    const first = await transform();
    await expect.poll(transform).not.toBe(first);
    await page.screenshot({ path: test.info().outputPath("loading-shimmer.png") });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await expect
      .poll(() => bar.evaluate((node) => getComputedStyle(node, "::after").animationName))
      .toBe("none");
  } finally {
    release();
  }
});

test("Insights opens on a written month whose claims link to their messages", async ({ page }) => {
  const writes = await serve(page, { answer: (period) => month(period, "current") });
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible();
  expect(writes).toEqual([]);
  const nav = page.getByRole("navigation", { name: "Insights pages" });
  await expect(nav.getByRole("link", { name: "Your month" })).toHaveAttribute(
    "aria-current",
    "page",
  );
  // One row of pages, Your month first, with no group label.
  await expect(nav.getByRole("link")).toHaveCount(9);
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

test("A written month shows priorities, habits by project, friction and what you keep asking for", async ({
  page,
}) => {
  await serve(page, { answer: (period) => month(period, "current") });
  await page.goto("/#/insights");
  // Every topic and area leads with its icon on a tile of its own colour,
  // and its share bar is drawn in the same colour.
  const worked = page.getByRole("region", { name: "What you worked on" });
  await expect(worked.locator('.tt[title="Billing"]')).toHaveCount(1);
  const tile = worked.locator(".tt").nth(1);
  const bar = worked.locator(".share-bar i").nth(1);
  expect(await tile.evaluate((node) => getComputedStyle(node).color)).toBe(
    await bar.evaluate((node) => getComputedStyle(node).backgroundColor),
  );
  const priorities = page.getByRole("region", { name: "What you prioritize" });
  await expect(priorities.locator('.tt[title="Reliability"]')).toHaveCount(1);
  await expect(priorities.getByRole("img", { name: "Reliability: 32% of chats" })).toBeVisible();
  await priorities.getByRole("radio", { name: "billing-service" }).click();
  await expect(priorities.getByRole("img", { name: "Reliability: 60% of chats" })).toBeVisible();
  await expect(priorities.getByText("Performance")).toHaveCount(0);
  const habits = page.getByRole("region", { name: "Your habits by project" });
  await habits.getByRole("button", { name: /You approve a plan a step at a time/ }).click();
  await expect(habits.getByText("“do steps 1 and 2. leave the views for now”")).toBeVisible();
  const friction = page.getByRole("region", { name: "Friction and fixes" });
  await expect(friction.getByText("Failing Windows tests waited days")).toBeVisible();
  const asks = page.getByRole("region", { name: "You keep asking for this" });
  await expect(asks.getByText("3 times in 3 separate chats")).toBeVisible();
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await asks.getByRole("button", { name: "Copy draft" }).click();
  await expect(asks.getByRole("button", { name: "Copied" })).toBeVisible();
});

test("Mashy writes an unwritten month by itself, asking once, and the page follows it", async ({
  page,
}) => {
  let reads = 0;
  let asks = 0;
  const writes = await serve(page, {
    answer: (period) => {
      reads += 1;
      // Unwritten, then written once the writing has ended.
      return month(period, asks < 3 ? "none" : "current");
    },
    // Being written for two answers, then done.
    writing: () => {
      asks += 1;
      return asks === 1
        ? { state: "idle" }
        : asks === 2
          ? { state: "writing", attempt: "a".repeat(32), started_at: new Date().toISOString() }
          : { state: "complete", attempt: "a".repeat(32), at: new Date().toISOString() };
    },
  });
  await page.goto("/#/insights");
  await expect(page.getByRole("status").filter({ hasText: "Writing your month" })).toContainText(
    "Each section will appear as it finishes.",
  );
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible({
    timeout: 20_000,
  });
  // The month is read once before and once after; only the writing is polled.
  expect(writes).toHaveLength(1);
  expect(reads).toBe(2);
  expect(asks).toBeGreaterThanOrEqual(3);
});

test.describe("whatever zone the browser is in", () => {
  test.use({ timezoneId: "America/Los_Angeles" });

  test("Your month counts in the configured home zone", async ({ page }) => {
    const asked: Period[] = [];
    await serve(page, {
      answer: (period) => {
        asked.push(period);
        return month(period, "current");
      },
      zone: { name: "Asia/Ho_Chi_Minh" },
    });
    await page.clock.setFixedTime(new Date("2026-12-09T12:00:00Z"));
    await page.goto("/#/insights");
    await expect(
      page.getByRole("heading", { name: /Moving billing to safer ground/ }),
    ).toBeVisible();
    // November 2026 from midnight in Ho Chi Minh City (UTC+7), not Los Angeles.
    expect(asked[0]).toEqual({
      start: "2026-10-31T17:00:00.000Z",
      end: "2026-11-30T17:00:00.000Z",
      time_zone: "Asia/Ho_Chi_Minh",
    });
    await expect(page.getByRole("combobox", { name: "Month to reflect on" })).toHaveText(
      "November 2026",
    );
  });

  test("changing the home zone in settings changes the months", async ({ page }) => {
    const asked: Period[] = [];
    await serve(page, {
      answer: (period) => {
        asked.push(period);
        return month(period, "current");
      },
      zone: { name: "Pacific/Auckland" },
    });
    await page.clock.setFixedTime(new Date("2026-12-09T12:00:00Z"));
    await page.goto("/#/insights");
    await expect(
      page.getByRole("heading", { name: /Moving billing to safer ground/ }),
    ).toBeVisible();
    expect(asked.at(-1)?.start).toBe("2026-10-31T11:00:00.000Z");

    await page.goto("/#/settings?section=insights");
    const field = page.getByRole("combobox", { name: "Home time zone" });
    await expect(field).toHaveValue("Pacific/Auckland");
    await field.fill("America/New_York");
    await page.getByRole("button", { name: "Save to file" }).click();
    await expect(page.getByRole("status")).toContainText("Saved 1 change");

    await page.goto("/#/insights");
    await expect
      .poll(() => asked.at(-1))
      .toEqual({
        start: "2026-11-01T04:00:00.000Z",
        end: "2026-12-01T05:00:00.000Z",
        time_zone: "America/New_York",
      });
  });
});

test.describe("in a zone known by two names", () => {
  test("a month written under the zone's other name is found and not written again", async ({
    page,
  }) => {
    // The writeup was saved for Asia/Ho_Chi_Minh, and the home zone is now
    // named Asia/Saigon. The service names a month by its instants and its
    // zone's offsets, so it answers with the saved writeup, whose period
    // keeps the name it was written with.
    const asked: string[] = [];
    const writes = await serve(page, {
      answer: (period) => {
        asked.push(period.time_zone);
        const saved = month({ ...period, time_zone: "Asia/Ho_Chi_Minh" }, "current");
        return {
          ...saved,
          json: { ...saved.json, data: { ...saved.json.data, context: reflectionContext(period) } },
        };
      },
      zone: { name: "Asia/Saigon" },
    });
    await page.goto("/#/insights");
    await expect(
      page.getByRole("heading", { name: /Moving billing to safer ground/ }),
    ).toBeVisible();
    expect(asked[0]).toBe("Asia/Saigon");
    await page.waitForTimeout(500);
    expect(writes).toEqual([]);
    await expect(page.getByRole("status").filter({ hasText: "Mashy is writing" })).toHaveCount(0);
  });
});

test("a failed writing says why and is tried again only when asked", async ({ page }) => {
  const failed: Wire["ReportSectionWriting"] = {
    state: "failed",
    attempt: "a".repeat(32),
    reason: "The model service needs more credits before Mashy can write.",
    at: "2026-12-09T12:00:00Z",
  };
  const writes = await serve(page, {
    answer: (period) => month(period, "none"),
    writing: () => failed,
  });
  await page.goto("/#/insights");
  await expect(
    page.getByRole("alert").filter({ hasText: "needs more credits" }).first(),
  ).toBeVisible();
  await page.waitForTimeout(500);
  expect(writes).toHaveLength(0);
  await page.getByRole("button", { name: "Retry this section" }).click();
  await expect.poll(() => writes.length).toBe(1);
});

test("a stale month is offered again, not rewritten by itself", async ({ page }) => {
  const writes = await serve(page, { answer: (period) => month(period, "stale") });
  await page.goto("/#/insights");
  await expect(page.getByText(/History has changed since this was written/).first()).toBeVisible();
  await page.waitForTimeout(500);
  expect(writes).toHaveLength(0);
  await page.getByRole("button", { name: "Rewrite this section" }).first().click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes).toEqual(["summary"]);
});

test("without Mashy the month shows its facts and where to set Mashy up", async ({ page }) => {
  const writes = await serve(page, { answer: (period) => month(period, "none"), mashy: false });
  await page.goto("/#/insights");
  await expect(
    page.getByText("This section has not been written for this scope and period.").first(),
  ).toBeVisible();
  await expect(page.getByRole("link", { name: "Set up Mashy" }).first()).toHaveAttribute(
    "href",
    "#/settings?section=assistant",
  );
  await expect(page.getByRole("button", { name: "Generate this section" }).first()).toBeDisabled();
  await expect(page.getByRole("region", { name: "Three numbers" })).toBeVisible();
  await page.waitForTimeout(500);
  expect(writes).toHaveLength(0);
});

test("without the Insights runtime the page counts what SQL can and says how to install it", async ({
  page,
}) => {
  await serve(page, {
    answer: () => ({
      status: 503,
      json: {
        error: {
          kind: "configuration",
          message: "This Mash server has no Mash Insights runtime running.",
          recommended_action: "insights install",
          retryable: false,
        },
      },
    }),
  });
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
  await serve(page, {
    answer: () => ({
      status: 500,
      json: { error: { kind: "internal", message: "Something broke.", retryable: false } },
    }),
  });
  await page.goto("/#/insights");
  await expect(page.getByText("Could not read your month")).toBeVisible();
  await expect(page.getByRole("heading", { name: /Install Insights/ })).toHaveCount(0);
});

test("old report links still open the overview", async ({ page }) => {
  await serve(page, { answer: () => ({ status: 500, json: { error: { message: "unused" } } }) });
  await page.goto("/#/insights?report=open-questions");
  await expect(
    page
      .getByRole("navigation", { name: "Insights pages" })
      .getByRole("link", { name: "Overview" }),
  ).toHaveAttribute("aria-current", "page");
});
