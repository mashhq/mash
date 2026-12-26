import { expect, test } from "@playwright/test";

// Chunk 2 rider (#366 carry-over): the mobile-specific pass Cycle 5 never
// verified. Every routed demo surface is loaded at a phone viewport and
// checked for horizontal overflow; the first run's screenshots were also
// visually reviewed surface by surface (all clean, Dec 26, 2026).
const demo = "http://127.0.0.1:8000/#/";
const surfaces = [
  { route: "", name: "home", heading: "Home" },
  { route: "search", name: "search", heading: "Chats" },
  { route: "search?q=token", name: "search-results", heading: "Search results" },
  { route: "chat/sign-in-tokens", name: "chat", heading: "Move sign-in to short-lived tokens" },
  { route: "graph", name: "graph", heading: "Start from something" },
];

test.use({ viewport: { width: 390, height: 844 } });

for (const { route, name, heading } of surfaces) {
  test(`mobile ${name} fits the phone viewport`, async ({ page }) => {
    await page.goto(`${demo}${route}`);
    const main = page.locator("#main");
    await expect(main.getByRole("heading", { name: heading, exact: true }).first()).toBeAttached();
    await page.waitForTimeout(600);
    const overflow = await page.evaluate(() => {
      const el = document.documentElement;
      return { scrollWidth: el.scrollWidth, innerWidth: window.innerWidth };
    });
    expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.innerWidth + 1);
  });
}
