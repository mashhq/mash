import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

const demo = "http://127.0.0.1:8000/#/";
const demoGraph = `${demo}graph`;

const routedSurfaces = [
  { route: "", heading: "Home" },
  { route: "search", heading: "Chats" },
  { route: "search?q=token", heading: "Search results" },
  { route: "search?q=xyzzyplugh", heading: "No chats match" },
  { route: "chat/sign-in-tokens", heading: "Move sign-in to short-lived tokens" },
  { route: "graph", heading: "Start from something" },
];

for (const { route, heading } of routedSurfaces) {
  test(`routes #/${route} renders its surface`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${demo}${route}`);
    const main = page.locator("#main");
    const expected = main.getByRole("heading", { name: heading, exact: true }).first();
    await expect(expected).toBeAttached();
    if (route === "search?q=token") {
      await expect(main.locator("[data-row]").first()).toBeVisible();
    } else {
      await expect(expected).toBeVisible();
    }
  });
}

test("search-results preview has one action and one highlighted message", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${demo}search?q=token`);

  const results = page.getByRole("region", { name: "Results", exact: true });
  await expect(results).toHaveCSS("width", "300px");
  const rows = results.locator("[data-row]");
  await expect(rows).toHaveCount(2);
  for (const row of await rows.all()) {
    await expect(row).toHaveCSS("height", "36px");
    await expect(row.locator(".mark svg")).toHaveCount(1);
  }
  await expect(results.locator(".sr-s, .sr-m, .sr-saved")).toHaveCount(0);

  const preview = page.getByRole("complementary", { name: "Preview" });
  await expect(preview.locator(".pv-message:not(.hit) + .pv-message.hit")).toBeVisible();
  await expect(preview.locator(".pv-message.hit")).toHaveCount(1);
  await expect(preview.locator(".pv-message.hit")).toHaveCSS("border-inline-start-width", "2px");
  await expect(preview.locator("footer")).toHaveCount(0);
  await expect(preview.getByRole("link")).toHaveCount(1);
  await expect(preview.getByRole("link", { name: "Open at this message" })).toHaveAttribute(
    "href",
    /#\/chat\/[^?]+\?.*message=[^&]+/,
  );
});

test("home-selected opens the selected chat in two clicks", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const response = await page.goto(demo);
  expect(response?.ok()).toBe(true);
  const context = page.getByRole("region", { name: "Home", exact: true });
  await expect(context, "Home mounts after the demo starts").toBeVisible({ timeout: 15_000 });
  await expect(context.getByRole("heading", { level: 2 })).toHaveText([
    "Needs you",
    "Working",
    "Quiet",
  ]);
  await expect(page.locator(".ov-tiles, .health-table")).toHaveCount(0);
  const statusTiles = context.locator(".agent-status .agent-state");
  await expect(statusTiles).toHaveCount(6);
  await expect(context.locator(".agent-status")).toHaveText("");
  for (const tile of await statusTiles.all()) {
    await expect(tile.locator(".mark svg")).toHaveCount(1);
    await expect(tile.locator(".mark")).toHaveCSS("width", "14px");
  }
  const choice = context.getByRole("button", { name: /Pick up mobile sign-in in Codex/ });
  await expect(choice).toBeVisible();
  for (const row of await context.locator(".home-row").all()) {
    await expect(row).toHaveCSS("height", "36px");
    await expect(row.locator(".mark svg")).toHaveCount(1);
    await expect(row.locator(".row-title")).toHaveCSS("white-space", "nowrap");
    expect(await row.locator("time").count()).toBeLessThanOrEqual(1);
  }
  await choice.click();
  await expect(choice).toHaveAttribute("aria-pressed", "true");
  const detail = page.locator(".home-detail");
  await expect(detail.getByRole("heading")).toHaveText("Pick up mobile sign-in in Codex");
  await expect(detail.locator(".mark")).toHaveCSS("width", "24px");
  const openChat = detail.getByRole("link", { name: "Open chat", exact: true });
  await expect(openChat).toHaveCSS("background-color", "rgb(231, 0, 1)");
  await openChat.click();
  await expect(page).toHaveURL(/#\/chat\/mobile-keychain-follow-up/);
});

test("home-selected captures the three status shapes without labels", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(demo);
  const liveMarker = page.locator(".agent-status .state-marker").first();
  await expect(liveMarker).toBeVisible();
  await liveMarker.evaluate((marker) => {
    const sample = document.createElement("div");
    sample.id = "status-marker-sample";
    sample.style.cssText =
      "position:fixed;inset:0 auto auto 0;z-index:10;display:flex;gap:12px;padding:8px;background:var(--bg-field)";
    for (const status of ["needs-you", "working", "quiet"]) {
      const shape = marker.cloneNode() as HTMLElement;
      shape.classList.remove("needs-you", "working", "quiet");
      shape.classList.add(status);
      shape.style.position = "static";
      sample.append(shape);
    }
    document.body.append(sample);
  });
  const sample = page.locator("#status-marker-sample");
  const markers = sample.locator(".state-marker");
  await expect(markers).toHaveCount(3);
  for (const marker of await markers.all()) {
    await expect(marker).toHaveCSS("width", "10px");
    await expect(marker).toHaveCSS("height", "10px");
  }
  await sample.screenshot({
    path: new URL("../../.orgkit/evidence/status-markers.png", import.meta.url).pathname,
  });
});

test("chats-list uses compact, icon-led rows", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${demo}search`);
  const rows = page.locator("#reslist [data-row]");
  await expect(rows.first()).toBeVisible();
  for (const row of await rows.all()) {
    await expect(row).toHaveCSS("height", "36px");
    await expect(row.locator(".mark svg")).toHaveCount(1);
    await expect(row.locator(".sr-title")).toHaveCSS("white-space", "nowrap");
  }
  await expect(page.locator(".sx-count, .sr-s, .sr-m")).toHaveCount(0);
});

test("search-none retains the query and offers three recovery actions", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${demo}search?q=xyzzyplugh`);
  await expect(page.locator("#search-query")).toHaveValue("xyzzyplugh");
  const state = page.locator(".search-empty");
  await expect(state.getByRole("heading")).toHaveText("No chats match");
  await expect(state.locator("a, button")).toHaveText([
    "Include subagent chats",
    "Search all machines",
    "Clear search",
  ]);
  await expect(state.locator("p")).toHaveCount(0);
  const copy = await state.locator("h2, a, button").allTextContents();
  expect(copy.join(" ").trim().split(/\s+/)).toHaveLength(11);
});

test("chat-memory makes the saved memory available through its tab", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${demo}chat/sign-in-tokens`);
  const tabs = page.getByRole("group", { name: "Chat view" });
  await expect(tabs.getByRole("radio")).toHaveText(["Chat", "Trace", "Memory"]);
  const memory = tabs.getByRole("radio", { name: "Memory" });
  await memory.click();
  await expect(memory).toBeChecked();
  const saved = page.getByRole("region", { name: "Memory", exact: true });
  await expect(saved.getByText(/^Saved from this chat/)).toBeVisible();
});

test.describe("rendered name residue", () => {
  const names = readFileSync(
    new URL("../../specs/features/ragabond-macro-v5/superseded-names.txt", import.meta.url),
    "utf8",
  )
    .split(/\r?\n/)
    .filter(Boolean)
    .map((name) => name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const residue = new RegExp(`\\b(?:${names.join("|")})\\b`, "i");

  for (const { route, heading } of routedSurfaces) {
    test(`checks #/${route}`, async ({ page }) => {
      await page.goto(`${demo}${route}`);
      await expect(
        page.getByRole("main").getByRole("heading", { name: heading, exact: true }).first(),
      ).toBeAttached();
      await expect(page.getByRole("link", { name: "Ragabond home" })).toBeVisible();
      await expect(page.locator("body")).not.toContainText(residue, { useInnerText: true });
    });
  }

  test("checks the open search palette", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(demo);
    await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible({
      timeout: 15_000,
    });
    await page
      .getByRole("navigation", { name: "Main" })
      .getByRole("button", { name: "Search", exact: true })
      .click();
    const palette = page.getByRole("dialog", { name: "Search" });
    await expect(palette).toBeVisible();
    await palette.getByRole("textbox").fill("token");
    await expect(palette.getByRole("link", { name: /Move sign-in/ })).toBeVisible();
    await expect(palette).not.toContainText(residue, { useInnerText: true });
  });

  test("checks the open Bondito band", async ({ page }) => {
    await page.goto(demo);
    await page.getByRole("button", { name: "Bondito", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Bondito", exact: true })).toBeVisible();
    await expect(page.locator("body")).not.toContainText(residue, { useInnerText: true });
  });
});

test("chat-transcript keeps its agent tile and graph destination", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${demo}chat/sign-in-tokens`);

  const header = page.locator(".chat-h");
  const overflow = header.getByRole("button", { name: "Chat actions", exact: true });
  await expect(overflow).toHaveCount(1);
  await expect(
    header.getByRole("button", { name: /Find in chat|Copy session ID|^Export$/ }),
  ).toHaveCount(0);
  await overflow.click();
  const actions = page.getByRole("menu", { name: "Chat actions" });
  await expect(actions.getByRole("menuitem", { name: "Find in chat" })).toBeVisible();
  await expect(actions.getByRole("menuitem", { name: "Copy session ID" })).toBeVisible();
  await expect(actions.getByRole("menuitem", { name: "Trace detail" })).toBeVisible();
  await expect(actions.getByRole("menuitem", { name: "Export to Markdown" })).toBeVisible();
  await page.keyboard.press("Escape");
  const title = header.locator(".ch-title");
  await expect(title.getByRole("heading")).toHaveText("Move sign-in to short-lived tokens");
  await expect(title.locator(".mark svg")).toBeVisible();
  await expect(title.locator(".mark")).toHaveCSS("width", "24px");
  await expect(header.locator(".chat-m").getByRole("link", { name: "Links" })).toHaveAttribute(
    "href",
    /#\/graph\?.*key=sign-in-tokens/,
  );
});

test("graph-start has one filter control and no active filter count", async ({ page }) => {
  await page.goto(demoGraph);

  await expect(page.getByRole("heading", { name: "Graph", exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Start from something" })).toBeVisible();
  await expect(page.getByRole("searchbox", { name: "Find a starting point" })).toBeVisible();
  const filter = page.getByRole("button", { name: "Filter", exact: true });
  await expect(filter).toHaveCount(1);
  await expect(filter).toHaveAttribute("aria-expanded", "false");
  await expect(filter).toHaveText("Filter");
  await expect(page.locator(".ge-filters button")).toHaveCount(1);
  await expect(page.locator(".ge-filters .chip")).toHaveCount(0);
});

test("graph-populated counts the chapter filter and keeps the selected chat", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(demoGraph);
  await page.getByRole("searchbox", { name: "Find a starting point" }).fill("Move sign-in");
  const chatTitle = "Move sign-in to short-lived tokens";
  await page
    .getByRole("list", { name: "Starting points" })
    .getByRole("button", { name: new RegExp(chatTitle) })
    .click();

  const filter = page.getByRole("button", { name: "Filter", exact: true });
  const panel = page.getByRole("region", { name: `Links of ${chatTitle}` });
  await expect(panel).toBeVisible();
  await expect(page.getByRole("heading", { name: "Start from something" })).toHaveCount(0);
  await expect(page.locator(".gc")).toBeVisible();
  await expect(page.locator(".ge-context")).toHaveCSS("width", "300px");
  await expect(panel.getByRole("link", { name: "Open chat" })).toHaveAttribute(
    "href",
    /#\/chat\/sign-in-tokens/,
  );
  await expect(filter).toHaveCount(1);
  await expect(page.locator(".ge-filters .chip")).toHaveCount(0);
  await filter.click();

  const chapters = page.getByRole("menuitemcheckbox", { name: "Chapters", exact: true });
  await expect(chapters).toHaveAttribute("aria-checked", "false");
  await chapters.click();
  await expect(chapters).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");

  await expect(filter).toHaveText(/Filter\s*1/);
  await expect(panel.getByRole("heading", { name: /^Chapters/ })).toBeVisible();
  await expect(page.locator(".gc-focus .mark svg")).toBeVisible();
  await expect(
    page
      .locator(".gc-relation")
      .filter({ hasText: /^chapter of$/ })
      .first(),
  ).toBeVisible();
});
