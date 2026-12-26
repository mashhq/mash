import { expect, type Page, test } from "@playwright/test";

const chat = {
  chat_id: "chat-1",
  node_id: "laptop",
  title: "Investigate the watcher",
  provider: "codex",
  project: "/work/mash",
  updated_at: Date.now(),
};

// The desktop app tells the page which system it is on before the page
// loads (desktop/src-tauri/src/frame.rs); a browser says nothing.
async function inShell(page: Page, shell?: string): Promise<void> {
  if (shell)
    await page.addInitScript((name) => Object.assign(window, { __MASH_SHELL__: name }), shell);
  await page.route("**/api/**", (route) =>
    route.fulfill({ json: { local_node: "laptop", chats: [chat], truncated: false } }),
  );
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/");
}

test("in a browser the rail keeps the mark and has no drag region", async ({ page }) => {
  await inShell(page);
  await expect(page.locator("html")).toHaveAttribute("data-shell", "browser");
  await expect(page.getByRole("link", { name: "Ragabond home" })).toBeVisible();
  await expect(page.locator(".rail-drag, #top")).toHaveCount(0);
});

test("in the Mac app the window can be dragged from the rail head", async ({ page }) => {
  await inShell(page, "macos");
  await expect(page.locator("html")).toHaveAttribute("data-shell", "macos");
  const strip = page.locator(".rail-drag");
  await expect(strip).toHaveAttribute("data-tauri-drag-region", "");
  const [cell, rail] = await Promise.all([
    strip.boundingBox(),
    page.locator("#rail").boundingBox(),
  ]);
  if (!cell || !rail) throw new Error("Missing the drag strip or rail");
  expect(cell.x).toBe(rail.x);
  expect(cell.y).toBe(rail.y);
  expect(Math.abs(cell.width - rail.width)).toBeLessThan(1);
  expect(cell.height).toBeLessThan(rail.height);
  await expect(page.getByRole("link", { name: "Ragabond home" })).toBeVisible();
});

test("on Windows and Linux the system draws the title bar and the mark stays", async ({ page }) => {
  for (const shell of ["windows", "linux"]) {
    await inShell(page, shell);
    await expect(page.locator("html")).toHaveAttribute("data-shell", shell);
    await expect(page.getByRole("link", { name: "Ragabond home" })).toBeVisible();
    await expect(page.locator(".rail-drag")).toHaveAttribute("data-tauri-drag-region", "");
  }
});

test("rows and buttons show the arrow; a link out of Mash shows the hand", async ({ page }) => {
  await inShell(page);
  const cursor = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((node) => getComputedStyle(node).cursor);
  expect(await cursor("#rail .rail-slot")).toBe("default");
  expect(await cursor("#rail button")).toBe("default");
  await page.evaluate(() => {
    const out = document.createElement("a");
    out.href = "https://ragabond.ai/";
    out.id = "out";
    out.textContent = "docs";
    document.body.append(out);
  });
  expect(await cursor("#out")).toBe("pointer");
  // The page does not bounce past its ends, and the frame's labels do not select.
  expect(await page.evaluate(() => getComputedStyle(document.body).overscrollBehaviorY)).toBe(
    "none",
  );
  expect(await page.locator("#rail").evaluate((node) => getComputedStyle(node).userSelect)).toBe(
    "none",
  );
});

test("in a browser a right-click on a chat opens the dashboard's own menu", async ({ page }) => {
  await inShell(page);
  const row = page.locator(".home-row").first();
  await row.click({ button: "right" });
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem")).toHaveText(["Open", "Copy Link"]);
  await expect(menu.getByRole("menuitem", { name: "Open" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Open" }).click();
  await expect(page).toHaveURL(/#\/chat\//);
  await expect(page.getByRole("menu")).toHaveCount(0);
});

test("in the app a right-click with no menu of Mash's opens nothing, but fields and selected text keep theirs", async ({
  page,
}) => {
  /** Right-clicks the first element matching `selector`; true when the page held the system's menu back. */
  const held = (selector: string) =>
    page
      .locator(selector)
      .first()
      .evaluate((node) => {
        const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
        node.dispatchEvent(event);
        return event.defaultPrevented;
      });
  await page.addInitScript(() =>
    Object.assign(window, { __MASH_DESKTOP__: true, __MASH_SHELL__: "macos" }),
  );
  await inShell(page);
  expect(await held("#main h1")).toBe(true);
  expect(await held("#rail .rail-slot")).toBe(true);
  await page.getByRole("button", { name: "Search", exact: true }).click();
  expect(await held("#q")).toBe(false);
  await page.keyboard.press("Escape");
  // The palette leaves with an animation; once it has gone, the selection
  // made next is the one the right-click sees.
  await expect(page.locator("#q")).toBeHidden();
  await page.locator("#main h1").first().selectText();
  expect(await held("#main h1")).toBe(false);
});

test("in a browser a right-click keeps the browser's menu", async ({ page }) => {
  await inShell(page);
  const held = await page
    .locator("#main h1")
    .first()
    .evaluate((node) => {
      const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
      node.dispatchEvent(event);
      return event.defaultPrevented;
    });
  expect(held).toBe(false);
});
