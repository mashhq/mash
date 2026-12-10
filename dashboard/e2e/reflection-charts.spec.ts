import { expect, type Page, test } from "@playwright/test";
import { reflectionContext } from "../src/demo/reflection";
import { reflectionWriteup } from "../src/demo/reflectionWriteup";

// The Insights pictures on "Your month": the weekday and hour heatmap and the
// map of chats, each asked for the month shown and
// the machines its reflection read. Answered by the demo's own fixtures.
type Period = { start: string; end: string; time_zone: string };
interface Sent {
  readonly path: string;
  readonly body: Record<string, unknown>;
}

async function serve(page: Page, options: { slowThemes?: boolean } = {}): Promise<Sent[]> {
  const sent: Sent[] = [];
  await page.clock.setFixedTime(new Date("2026-12-09T12:00:00Z"));
  await page.route("**/api/**", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/insights/status")
      return route.fulfill({ json: { available: true, message: "Ready" } });
    // The demo machine's home zone, which its fixtures count months in.
    if (url.pathname === "/api/insights/time-zone")
      return route.fulfill({ json: { time_zone: "UTC", source: "configured" } });
    if (url.pathname === "/api/assistant")
      return route.fulfill({ json: { enabled: false, model: null } });
    if (url.pathname === "/api/insights/reflection") {
      const period: Period = {
        start: url.searchParams.get("start") ?? "",
        end: url.searchParams.get("end") ?? "",
        time_zone: url.searchParams.get("tz") ?? "",
      };
      return route.fulfill({
        json: {
          context: reflectionContext(period),
          writeup: reflectionWriteup(period),
          writeup_state: "current",
          stale_reason: null,
          saved_at: period.end,
          writing: null,
        },
      });
    }
    if (url.pathname === "/api/insights/query" || url.pathname === "/api/insights/analysis") {
      const body = route.request().postDataJSON() as Record<string, unknown>;
      sent.push({ path: url.pathname, body });
      if (options.slowThemes && url.pathname === "/api/insights/analysis") return; // never answered
      // The demo's fixtures run in the page, where the dev server compiles them.
      const answer = await page.evaluate(
        async ([path, request]) => {
          const demo = await import(/* @vite-ignore */ `${"/src/demo/insights.ts"}`);
          return demo.insightDemo(path, request, Date.now()) as { status: number; body: unknown };
        },
        [url.pathname, body] as const,
      );
      return route.fulfill({ status: answer.status, json: answer.body });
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
  return sent;
}

/** What the page asked for each chart, last first. */
function asked(sent: readonly Sent[]) {
  const query = sent.filter((item) => item.path === "/api/insights/query").at(-1)?.body;
  const themes = sent
    .filter((item) => item.path === "/api/insights/analysis")
    .map((item) => item.body.request as Record<string, unknown>);
  return {
    query,
    themes,
    map: themes.filter((request) => request.action === "clusters").at(-1),
  };
}

// The browser is in Berlin; the months and hours are the home zone's (UTC).
test.use({ timezoneId: "Europe/Berlin" });

test("the month shows its heatmap and map in their sections, for its period", async ({ page }) => {
  const sent = await serve(page);
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible();

  const pattern = page.getByRole("region", { name: "A pattern in your time" });
  await pattern.scrollIntoViewIfNeeded();
  await expect(
    pattern.getByText("Prompts you typed, by weekday and hour, in UTC time"),
  ).toBeVisible();
  await expect(pattern.locator(".chart svg")).toBeVisible();

  const worked = page.getByRole("region", { name: "What you worked on" });
  await worked.locator(".month-map").scrollIntoViewIfNeeded();
  const key = worked.getByRole("list", { name: "Map key" });
  await expect(key).toContainText("Billing data and exports");
  await expect(key).toContainText("In no topic");
  await expect(
    worked.locator(".month-map .chart svg path[role='graphics-symbol']").first(),
  ).toBeAttached();

  // November 2026 in the home zone, on the machines the reflection read.
  const start = "2026-11-01T00:00:00.000Z";
  const end = "2026-12-01T00:00:00.000Z";
  const { query, themes, map } = asked(sent);
  expect(query?.selection).toEqual({ start: Date.parse(start), end: Date.parse(end) });
  expect(query?.parameters).toEqual({ tz: "UTC" });
  expect([...((query?.nodes as string[]) ?? [])].sort()).toEqual([
    "build-box",
    "laptop",
    "workstation",
  ]);
  // The map is the month's one Themes run: no project timeline is built.
  expect(themes.every((request) => request.action === "clusters" && !request.timeline)).toBe(true);
  await expect(worked.getByRole("group", { name: "Project phases" })).toHaveCount(0);
  const selection = map?.selection as Record<string, unknown>;
  expect(selection.start).toBe(start);
  expect(selection.end).toBe(end);
  expect([...(selection.sources as string[])].sort()).toEqual([
    "demo-build-box",
    "demo-laptop",
    "demo-workstation",
  ]);

  // Another month asks again, for that month.
  await page.getByRole("combobox", { name: "Month to reflect on" }).click();
  await page.getByRole("option", { name: "October 2026" }).click();
  // The heatmap loads as it nears the screen, below friction and repeats.
  await page.getByRole("region", { name: "A pattern in your time" }).scrollIntoViewIfNeeded();
  await expect
    .poll(() => asked(sent).query?.selection)
    .toEqual({
      start: Date.parse("2026-10-01T00:00:00.000Z"),
      end: Date.parse("2026-11-01T00:00:00.000Z"),
    });
  await page.locator(".month-map").scrollIntoViewIfNeeded();
  await expect
    .poll(() => (asked(sent).map?.selection as Record<string, unknown> | undefined)?.start)
    .toBe("2026-10-01T00:00:00.000Z");
});

test("a point on the month's map opens its chat", async ({ page }) => {
  await serve(page);
  await page.goto("/#/insights");
  const map = page.locator(".month-map");
  await map.scrollIntoViewIfNeeded();
  const point = map.locator(".chart svg path[role='graphics-symbol']").first();
  await expect(point).toBeAttached();
  await point.dispatchEvent("click");
  const chat = map.getByRole("complementary", { name: "Selected chat" });
  await expect(chat.getByRole("link", { name: "Open chat" })).toHaveAttribute("href", /#\/chat\//);
  await expect(chat.getByRole("button", { name: "View group" })).toHaveCount(0);
});

test("the text is read while the slow charts are still being made", async ({ page }) => {
  await serve(page, { slowThemes: true });
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible();
  await page.locator(".month-map").scrollIntoViewIfNeeded();
  await expect(
    page.getByRole("status").filter({ hasText: "Finding related chats…" }),
  ).toBeVisible();
  await expect(page.getByRole("region", { name: "Where you work well" })).toBeVisible();
});
