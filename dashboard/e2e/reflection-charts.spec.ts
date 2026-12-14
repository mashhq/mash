import { expect, type Page, test } from "@playwright/test";
import { reflectionContext } from "../src/demo/reflection";
import { reflectionWriteup } from "../src/demo/reflectionWriteup";
import { reportPage } from "../src/demo/reportPage";
import type { Wire } from "../src/lib/routes";
import { findPoint, mapReady } from "./mapPoints";

// The Insights pictures on "Your month": the weekday and hour heatmap and the
// map of chats, each asked for the month shown and
// the machines its reflection read. Answered by the demo's own fixtures.
interface Sent {
  readonly path: string;
  readonly body: Record<string, unknown>;
}

async function serve(
  page: Page,
  options: { slowThemes?: boolean; staleTopics?: boolean } = {},
): Promise<Sent[]> {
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
    if (url.pathname === "/api/insights/documents/month") {
      const preset = route.request().postDataJSON() as Wire["ReportMonthPreset"];
      const start = new Date(`${preset.month}T00:00:00Z`);
      const end = new Date(start);
      end.setUTCMonth(end.getUTCMonth() + 1);
      const period = {
        start: start.toISOString(),
        end: end.toISOString(),
        time_zone: preset.time_zone,
      };
      const answer = reportPage(reflectionContext(period), reflectionWriteup(period), preset);
      if (options.staleTopics) {
        const topics = answer.data.sections.find((section) => section.kind === "topics");
        if (topics?.result) topics.result.state = "stale";
      }
      return route.fulfill({ json: answer });
    }
    if (
      url.pathname === "/api/insights/documents/month/writing" ||
      url.pathname === "/api/insights/documents/writing"
    )
      return route.fulfill({ json: { state: "idle" } });
    if (url.pathname === "/api/insights/documents/chart") {
      const body = route.request().postDataJSON() as Record<string, unknown>;
      sent.push({ path: url.pathname, body });
      if (options.slowThemes && body.section_id === "chat_map") return; // never answered
      // The demo's fixtures run in the page, where the dev server compiles them.
      const answer = await page.evaluate(async (request) => {
        const demo = await import(/* @vite-ignore */ `${"/src/demo/insights.ts"}`);
        const charts = await import(/* @vite-ignore */ `${"/src/lib/reflectionCharts.ts"}`);
        const preset = request.preset as { month: string; time_zone: string };
        const start = new Date(`${preset.month}T00:00:00Z`);
        const end = new Date(start);
        end.setUTCMonth(end.getUTCMonth() + 1);
        const period = {
          start: start.toISOString(),
          end: end.toISOString(),
          timeZone: preset.time_zone,
          label: "",
          short: "",
        };
        if (request.section_id === "chat_map")
          return demo.insightDemo(
            "/api/insights/analysis",
            { request: charts.monthThemes(period, null) },
            Date.now(),
          );
        return demo.insightDemo(
          "/api/insights/query",
          {
            sql: request.hour
              ? "SELECT count(*) AS hour_prompts FROM messages"
              : "SELECT count(*) AS weekday FROM messages",
            parameters: request.hour
              ? { tz: preset.time_zone, ...(request.hour as object) }
              : { tz: preset.time_zone },
          },
          Date.now(),
        );
      }, body);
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
  return {
    query: sent.filter((item) => item.body.section_id === "activity" && !item.body.hour).at(-1)
      ?.body,
    map: sent.filter((item) => item.body.section_id === "chat_map").at(-1)?.body,
  };
}

// The browser is in Berlin; the months and hours are the home zone's (UTC).
test.use({ timezoneId: "Europe/Berlin" });

test("the month shows its heatmap and map in their sections, for its period", async ({ page }) => {
  const sent = await serve(page);
  await page.goto("/#/insights");
  await expect(page.getByRole("heading", { name: /Moving billing to safer ground/ })).toBeVisible();

  const pattern = page.getByRole("region", { name: "Activity", exact: true });
  await pattern.locator(".month-activity").scrollIntoViewIfNeeded();
  await expect(
    pattern.getByText("Prompts you typed, by weekday and hour, in UTC time"),
  ).toBeVisible();
  await expect(pattern.getByRole("img", { name: "Prompts by weekday and hour" })).toBeVisible({
    timeout: 20_000,
  });

  const worked = page.getByRole("region", { name: "Chat map", exact: true });
  await worked.locator(".month-map").scrollIntoViewIfNeeded();
  const key = worked.getByRole("list", { name: "Map key" });
  await expect(key).toContainText("Billing data and exports");
  await expect(key).toContainText("In no topic");
  await mapReady(worked.locator(".month-map .cluster-map"));

  // November 2026 in the home zone, on the machines the reflection read.
  const { query, map } = asked(sent);
  expect(query?.preset).toEqual({ month: "2026-11-01", time_zone: "UTC" });
  expect(query?.expected_scope_key).toBe("demo-month:2026-11-01:UTC");
  expect(query?.expected_source_revision).toBe("demo-1");
  expect(map).toEqual({ ...query, section_id: "chat_map" });
  await expect(worked.getByRole("group", { name: "Project phases" })).toHaveCount(0);

  // Another month asks again, for that month.
  await page.getByRole("combobox", { name: "Month to reflect on" }).click();
  await page.getByRole("option", { name: "October 2026" }).click();
  // The heatmap loads as it nears the screen, below friction and repeats.
  await page.getByRole("region", { name: "Activity", exact: true }).scrollIntoViewIfNeeded();
  await expect
    .poll(() => asked(sent).query?.preset)
    .toEqual({ month: "2026-10-01", time_zone: "UTC" });
  await page.locator(".month-map").scrollIntoViewIfNeeded();
  await expect
    .poll(() => asked(sent).map?.preset)
    .toEqual({ month: "2026-10-01", time_zone: "UTC" });
});

test("a point on the month's map opens its chat", async ({ page }) => {
  await serve(page);
  await page.goto("/#/insights");
  const map = page.locator(".month-map");
  await map.scrollIntoViewIfNeeded();
  const point = await findPoint(page, map.locator(".cluster-map"));
  await page.mouse.click(point.x, point.y);
  const chat = map.getByRole("complementary", { name: "Selected chat" });
  await expect(chat.getByRole("link", { name: "Open chat" })).toHaveAttribute("href", /#\/chat\//);
  await expect(chat.getByRole("button", { name: "View group" })).toHaveCount(0);
  const link = chat.getByRole("link", { name: "Open chat" });
  const href = await link.getAttribute("href");
  await link.click();
  expect(await page.evaluate(() => location.hash)).toBe(href);
});

test("stale written topics do not label a current report map", async ({ page }) => {
  await serve(page, { staleTopics: true });
  await page.goto("/#/insights");
  const map = page.getByRole("region", { name: "Chat map", exact: true });
  await map.scrollIntoViewIfNeeded();
  await mapReady(map.locator(".cluster-map"));
  const key = map.getByRole("list", { name: "Map key" });
  await expect(key).toContainText("tests · reliability");
  await expect(key).not.toContainText("Billing data and exports");
  await expect(
    map.getByText("Your chats placed by what they are about, in the groups Mash found"),
  ).toBeVisible();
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

test("a heatmap cell names its hour, and opens the chats prompted in it", async ({ page }) => {
  const sent = await serve(page);
  await page.goto("/#/insights");
  const pattern = page.getByRole("region", { name: "Activity", exact: true });
  await pattern.scrollIntoViewIfNeeded();
  const cell = pattern.locator('rect[aria-label^="16, Tue, "]');
  await expect(cell).toBeAttached({ timeout: 20_000 });
  await cell.hover({ force: true });
  const tip = pattern.getByRole("tooltip");
  await expect(tip).toContainText("Tuesday 4 PM · 12 prompts");
  await page.keyboard.press("Escape");
  await expect(tip).toHaveCount(0);

  await cell.dispatchEvent("click");
  const sheet = page.getByRole("dialog", { name: "Tuesday 4 PM" });
  await expect(sheet).toBeVisible();
  // The hour's chats, asked for that weekday and hour of the month, in its zone.
  const hour = sent.find((item) => item.body.hour)?.body;
  expect(hour).toEqual({ ...asked(sent).query, hour: { weekday: 2, hour: 16 } });
  const links = sheet.getByRole("list", { name: "Chats" }).getByRole("link");
  await expect(links.first()).toBeVisible();
  expect(await links.count()).toBeGreaterThan(0);
  const href = (await links.first().getAttribute("href")) ?? "";
  expect(href).toMatch(/^#\/chat\/[^?]+\?node=\w/);
  await links.first().click();
  await expect(sheet).toBeHidden();
  expect(await page.evaluate(() => location.hash)).toBe(href);
});

test("a topic's or an area's bar opens its chats", async ({ page }) => {
  await serve(page);
  await page.goto("/#/insights");
  const period = {
    start: "2026-11-01T00:00:00.000Z",
    end: "2026-12-01T00:00:00.000Z",
    time_zone: "UTC",
  };
  const context = reflectionContext(period);
  const writeup = reflectionWriteup(period);
  const worked = page.getByRole("region", { name: "What you worked on" });
  const topic = [...writeup.topics].sort((a, b) => (b.share ?? -1) - (a.share ?? -1))[0];
  if (!topic) throw new Error("No topic");
  await worked.getByRole("button", { name: new RegExp(`^${topic.name}, `) }).click();
  const sheet = page.getByRole("dialog", { name: topic.name });
  const titles = topic.chats.map(
    (ref) => context.chats.find((chat) => chat.ref.chat_id === ref.chat_id)?.title ?? "",
  );
  await expect(sheet.getByRole("listitem")).toHaveCount(titles.length);
  for (const title of titles) await expect(sheet.getByRole("link", { name: title })).toBeVisible();
  const first = topic.chats[0];
  const title = titles[0] ?? "";
  await sheet.getByRole("link", { name: title }).click();
  await expect(page).toHaveURL(new RegExp(`#/chat/${encodeURIComponent(first?.chat_id ?? "")}\\?`));

  await page.goto("/#/insights");
  const priorities = page.getByRole("region", { name: "What you prioritize" });
  const area = priorities.getByRole("button", { name: /: open its \d+ chats?$/ }).first();
  const count = Number((await area.getAttribute("aria-label"))?.match(/open its (\d+)/)?.[1]);
  await area.click();
  await expect(page.getByRole("dialog").getByRole("listitem")).toHaveCount(count);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});
