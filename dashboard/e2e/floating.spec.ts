import { expect, type Page, type Route, test } from "@playwright/test";

const PHONE = 390;
const toggle = (page: Page) =>
  page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "Bondito", exact: true });

/**
 * Answers for one long chat, and holds each change stream open; `grow` adds
 * a message and ends the next stream saying the chat changed.
 */
async function longChat(page: Page): Promise<{ grow: () => Promise<void> }> {
  let count = 30;
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [], next_offset: null } }),
  );
  await page.route("**/api/chats**", (route) =>
    route.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: [
          { chat_id: "long", node_id: "local", provider: "codex", title: "Long", updated_at: 1 },
        ],
      },
    }),
  );
  await page.route("**/api/chat?**", (route) =>
    route.fulfill({
      json: {
        message_count: count,
        messages: Array.from({ length: count }, (_, index) => ({
          id: `m${index}`,
          ordinal: index,
          role: index % 2 ? "assistant" : "user",
          content: `Message number ${index}. ${"Ordinary text to fill the page. ".repeat(12)}`,
        })),
      },
    }),
  );
  const streams: Route[] = [];
  await page.route("**/api/events", (route) => {
    streams.push(route);
  });
  // One more message arrives, and Mash says the chat changed.
  const grow = async (): Promise<void> => {
    count += 1;
    await expect.poll(() => streams.length, { timeout: 15_000 }).toBeGreaterThan(0);
    const change = { node: "local", revision: count, chats: ["long"], all: false, records: false };
    await streams.shift()?.fulfill({
      contentType: "text/event-stream",
      body: `event: change\ndata: ${JSON.stringify(change)}\n\n`,
    });
  };
  return { grow };
}

/** Opens a long chat and leaves the reader part way down it. */
async function midChat(page: Page, width: number, height: number) {
  await page.setViewportSize({ width, height });
  const chat = await longChat(page);
  await page.goto("/#/chat/long");
  await expect(page.locator("#message-m29")).toBeInViewport();
  await page.evaluate(() => window.scrollTo({ top: 300, behavior: "instant" }));
  await expect(toggle(page)).toBeInViewport();
  return chat;
}

async function scrollBy(page: Page, top: number): Promise<void> {
  await page.evaluate(async (top) => {
    const moved = new Promise((done) => addEventListener("scroll", done, { once: true }));
    window.scrollBy({ top, behavior: "instant" });
    await moved;
  }, top);
}

test("on a phone the rail toggle stays reachable while scrolling", async ({ page }) => {
  await midChat(page, PHONE, 844);
  await expect(page.getByRole("navigation", { name: "Chat ends" })).toBeHidden();
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeInViewport();
  await expect(toggle(page)).toHaveCSS("pointer-events", "auto");
  await scrollBy(page, -40);
  await expect(toggle(page)).toBeInViewport();
  await toggle(page).click();
  await expect(page.getByRole("region", { name: "Bondito" })).toBeVisible();
});

test("on a phone the rail toggle stays reachable near the end", async ({ page }) => {
  await midChat(page, PHONE, 844);
  await page.evaluate(() => window.scrollTo({ top: document.documentElement.scrollHeight }));
  await expect(toggle(page)).toBeInViewport();
  await expect(toggle(page)).toHaveCSS("pointer-events", "auto");
});

test("a rail toggle the keyboard has reached stays in view", async ({ page }) => {
  await midChat(page, PHONE, 844);
  await page.keyboard.press("Shift");
  await toggle(page).focus();
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeFocused();
  await expect(toggle(page)).toBeInViewport();
});

test("the rail toggle stays in view while Bondito is open beside the page", async ({ page }) => {
  await midChat(page, 760, 900);
  await toggle(page).click();
  await expect(page.getByRole("region", { name: "Bondito" })).toBeVisible();
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeInViewport();
  await expect(toggle(page)).toHaveAttribute("aria-expanded", "true");
});

test("on a wide screen scrolling leaves the rail toggle and chat jumps alone", async ({ page }) => {
  await midChat(page, 1440, 900);
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeInViewport();
  await expect(page.locator(".ends")).toHaveCSS("pointer-events", "auto");
  await expect(page.locator(".ends")).toHaveCSS("opacity", "1");
});

test("on a phone the rail toggle stays while new messages are offered", async ({ page }) => {
  const chat = await midChat(page, PHONE, 844);
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeInViewport();
  await chat.grow();
  await expect(page.getByRole("button", { name: "1 new message" })).toBeVisible();
  await scrollBy(page, 120);
  await expect(toggle(page)).toBeInViewport();
});

test("with reduced motion the rail toggle stays in place", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await midChat(page, PHONE, 844);
  await scrollBy(page, 120);
  await expect(toggle(page)).toHaveCSS("opacity", "1");
  await expect(toggle(page)).toHaveCSS("transform", "none");
});

for (const width of [PHONE, 1440]) {
  test(`the rail toggle leaves a bottom-right control reachable at ${width}px`, async ({
    page,
  }) => {
    await midChat(page, width, 900);
    await page.evaluate(() => {
      const button = document.createElement("button");
      button.id = "under";
      button.textContent = "Copy";
      Object.assign(button.style, {
        position: "fixed",
        right: "0",
        bottom: "0",
        width: "100px",
        height: "90px",
      });
      document.body.append(button);
    });
    await page.locator("#under").click();
    await expect(toggle(page)).toBeInViewport();
    await expect(toggle(page)).toHaveCSS("pointer-events", "auto");
  });
}
