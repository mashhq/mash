import { expect, test } from "@playwright/test";
import baseline from "./search-parity.baseline.json" with { type: "json" };
import { mockShell, rail } from "./shell";

test("a skip link is the first stop and lands on the page's content", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/#/projects");
  // Tab only once the page is drawn, or the key lands before the link exists.
  await expect(rail(page).getByRole("link", { name: "Chats", exact: true })).toBeVisible();
  await page.keyboard.press("Tab");
  const skip = page.getByRole("link", { name: "Skip to content" });
  await expect(skip).toBeFocused();
  await expect(skip).toBeInViewport();
  await page.keyboard.press("Enter");
  await expect(page.locator("#main")).toBeFocused();
  // The route stays where it was.
  await expect(page).toHaveURL(/#\/projects$/);
  await page.keyboard.press("Tab");
  expect(
    await page.evaluate(() => document.getElementById("main")?.contains(document.activeElement)),
  ).toBe(true);
});

test("each rail destination occupies one tab stop", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/#/settings");
  const chats = rail(page).getByRole("link", { name: "Chats", exact: true });
  await chats.focus();
  await page.keyboard.press("Tab");
  await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toBeFocused();
});

test("the palette holds focus and returns it to Search on Escape", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mockShell(page);
  await page.goto("/");
  const search = rail(page).getByRole("button", { name: "Search", exact: true });
  await search.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("#q")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.locator(".search-palette").locator(":focus")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Search" })).toHaveCount(0);
  await expect(search).toBeFocused();
});

test("Escape closes a filter menu and returns focus to its chip", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/#/search");
  const chip = page.getByRole("button", { name: "any agent", exact: true });
  await chip.focus();
  await page.keyboard.press("Enter");
  await expect(chip).toHaveAttribute("aria-expanded", "true");
  // The menu takes focus and the arrow keys move through its choices.
  await page.keyboard.press("ArrowDown");
  await expect
    .poll(() => page.evaluate(() => document.activeElement?.closest(".fmenu") !== null))
    .toBe(true);
  await page.keyboard.press("Escape");
  await expect(chip).toHaveAttribute("aria-expanded", "false");
  await expect(chip).toBeFocused();
});

test("the search box shows a focus ring", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/");
  await expect(rail(page).getByRole("button", { name: "Search", exact: true })).toBeVisible();
  await page.keyboard.press("Control+k");
  const box = page.locator(".search-palette form.box");
  await expect(page.locator("#q")).toBeFocused();
  await expect(box).toHaveCSS("outline-style", "solid");
  await expect(box).toHaveCSS("outline-width", "2px");
});

test("the rail marks recent chats without a query and Search with one", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/#/search");
  const chats = rail(page).getByRole("link", { name: "Chats", exact: true });
  const search = rail(page).getByRole("button", { name: "Search" });
  await expect(chats).toHaveAttribute("aria-current", "page");
  await expect(search).not.toHaveAttribute("aria-current", "page");
  await page.goto("/#/search?q=deploy");
  await expect(search).toHaveAttribute("aria-current", "page");
  await expect(chats).not.toHaveAttribute("aria-current", "page");
});

test("the rail's Search row focuses the search field", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await mockShell(page);
  await page.goto("/#/settings");
  await rail(page).getByRole("button", { name: "Search" }).click();
  await expect(page.locator("#q")).toBeFocused();
  await expect(page).toHaveURL(/#\/settings$/);
});

test("the scoped token query preserves the demo search route and result order", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("http://127.0.0.1:8000/#/");
  const search = rail(page).getByRole("button", { name: "Search", exact: true });
  await expect(search).toBeVisible();
  const field = page.locator(".search-palette #q");
  await expect(field).toBeHidden();
  for (const shortcut of ["Control+k", "Meta+k"]) {
    await page.keyboard.press(shortcut);
    await expect(field).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(field).toBeHidden();
  }
  await search.click();
  await expect(field).toBeFocused();
  await field.fill(baseline.query);
  await field.press("Enter");

  await expect.poll(() => new URL(page.url()).hash).toBe(baseline.route);
  const rows = page.locator("#reslist [data-row]");
  await expect(rows).toHaveCount(baseline.results.length);
  await expect
    .poll(() =>
      rows.evaluateAll((items) =>
        items.map((row) => {
          const hash = new URL((row as HTMLAnchorElement).href).hash;
          const [path = ""] = hash.split("?", 1);
          return decodeURIComponent(path.slice("#/chat/".length));
        }),
      ),
    )
    .toEqual(baseline.results);
});

test("on a short screen the rail can scroll to its last destination", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 560 });
  await mockShell(page);
  await page.goto("/#/agents");
  const settings = rail(page).getByRole("link", { name: "Settings", exact: true });
  await settings.focus();
  await expect(settings).toBeInViewport({ ratio: 1 });
});
