import { expect, type Page, test } from "@playwright/test";
import { recordFixture } from "./record-fixtures";

const now = Date.now();
const chat = (id: string, node: string) => ({
  chat_id: id,
  node_id: node,
  provider: "codex",
  title: `${id} on ${node}`,
  project: "/work/storefront",
  updated_at: now,
});
const chats = [
  chat("sign-in", "laptop"),
  chat("checkout", "workstation"),
  chat("queue", "workstation"),
];

async function mock(page: Page): Promise<URL[]> {
  const asked: URL[] = [];
  await page.route("**/api/**", (route) => {
    const url = new URL(route.request().url());
    asked.push(url);
    if (url.pathname === "/api/chats")
      return route.fulfill({
        json: {
          local_node: "laptop",
          truncated: false,
          chats,
        },
      });
    if (url.pathname === "/api/records")
      return route.fulfill({
        json: {
          records: [{ ...recordFixture(), node_id: "workstation" }],
          next_offset: null,
        },
      });
    if (url.pathname === "/api/search") {
      const machine = url.searchParams.get("machine");
      return route.fulfill({
        json: {
          results: chats
            .filter((chat) => !machine || chat.node_id === machine)
            .map((chat) => ({
              ...chat,
              matches: [{ message_id: `${chat.chat_id}-m`, snippet: "tokens" }],
            })),
          next_offset: null,
        },
      });
    }
    return route.fulfill({ json: {} });
  });
  return asked;
}

const menu = (page: Page) => page.getByRole("menu", { name: "Show history from" });
async function openSwitcher(page: Page): Promise<void> {
  if ((page.viewportSize()?.width ?? 0) <= 800) {
    await page.getByRole("button", { name: "Open navigation" }).click();
    await page.locator("#rail .vw-b").click();
  } else await page.locator("#top .vw-b").click();
  await expect(menu(page)).toBeVisible();
}

for (const width of [1440, 390]) {
  test.describe(`machine filter at ${width}px`, () => {
    test.use({ viewport: { width, height: 900 } });
    test("lists all machines and filters the same server catalogue", async ({ page }) => {
      const asked = await mock(page);
      await page.goto("/#/search");
      await expect(
        page.locator("#reslist").getByText("sign-in on laptop", { exact: true }),
      ).toBeVisible();
      await expect(
        page.locator("#reslist").getByText("checkout on workstation", { exact: true }),
      ).toBeVisible();
      await openSwitcher(page);
      await expect(menu(page).getByRole("menuitemradio")).toHaveCount(3);
      await menu(page)
        .getByRole("menuitemradio", { name: /workstation/ })
        .click();
      await page.keyboard.press("Escape");
      await expect(
        page.locator("#reslist").getByText("sign-in on laptop", { exact: true }),
      ).toHaveCount(0);
      await expect(
        page.locator("#reslist").getByText("checkout on workstation", { exact: true }),
      ).toBeVisible();
      expect(asked.some((url) => url.pathname.startsWith("/api/peer/"))).toBe(false);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    });
  });
}

test("machine selection applies to search and memories", async ({ page }) => {
  const asked = await mock(page);
  await page.goto("/#/search?q=tokens&scope=node%3Aworkstation");
  await expect
    .poll(() => asked.find((url) => url.pathname === "/api/search")?.searchParams.get("machine"))
    .toBe("workstation");
  await page.goto("/#/records");
  await expect
    .poll(() =>
      asked.some(
        (url) => url.pathname === "/api/records" && url.searchParams.get("node") === "workstation",
      ),
    )
    .toBe(true);
  expect(asked.some((url) => url.searchParams.has("shared"))).toBe(false);
});

test("an earlier local link selects its original machine", async ({ page }) => {
  await mock(page);
  await page.goto("/#/search?scope=local");
  await expect(
    page.locator("#reslist").getByText("sign-in on laptop", { exact: true }),
  ).toBeVisible();
  await expect(
    page.locator("#reslist").getByText("checkout on workstation", { exact: true }),
  ).toHaveCount(0);
});

test("a server failure stays visible and retry returns to the selected machine", async ({
  page,
}) => {
  const asked = await mock(page);
  let offline = true;
  await page.route("**/api/chats?**", async (route) => {
    if (offline)
      await route.fulfill({
        status: 503,
        json: { error: { message: "Mash server is unavailable" } },
      });
    else await route.fallback();
  });
  await page.goto("/#/search?scope=node%3Aworkstation");
  await expect(page.getByText(/Mash server is unavailable/).first()).toBeVisible();
  offline = false;
  await page.getByRole("button", { name: "Retry", exact: true }).first().click();
  await expect(
    page.locator("#reslist").getByText("checkout on workstation", { exact: true }),
  ).toBeVisible();
  await expect(
    page.locator("#reslist").getByText("sign-in on laptop", { exact: true }),
  ).toHaveCount(0);
  expect(asked.some((url) => url.pathname.startsWith("/api/peer/"))).toBe(false);
});
