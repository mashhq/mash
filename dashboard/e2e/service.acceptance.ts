import type { Page } from "@playwright/test";
import { expect, test } from "./service-fixture";
import { appended, original, statement } from "./service-history";
import { fitsViewport, followRail, openRail, searchBox } from "./shell";

async function machine(page: Page, name: string): Promise<void> {
  await openRail(page);
  await page.locator(".vw-b:visible").click();
  await page.getByRole("menuitemradio", { name: new RegExp(`^${name}`) }).click();
  await followRail(page, "Chats");
}

test("real service setup, history, analytics and restart recovery", async ({
  page,
  context,
  service,
}, info) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  let transcript = "";
  await test.step("save setup and run native ingestion from the browser", async () => {
    await page.goto(`${service.url}/#/setup`);
    await expect(page.getByText("Your Mash server is ready.")).toBeVisible();
    await expect(page.getByRole("region", { name: "Set up Mash" })).toContainText("Claude Code");
    await expect(page.getByText("no agents", { exact: true })).toBeVisible();
    const saved = page.waitForResponse(
      (response) =>
        response.url().endsWith("/api/services/setup") && response.request().method() === "POST",
    );
    await page.getByRole("button", { name: "Set up and index" }).click();
    expect((await saved).status()).toBe(200);
    await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
    await expect(page.getByRole("status")).toContainText(
      "Uploaded 1 history source. 0 sources were already current.",
    );
    expect(await fitsViewport(page)).toBe(true);
    await page.screenshot({ path: info.outputPath("setup.png"), fullPage: true });
    await page.getByRole("link", { name: "Open your chats" }).click();
  });

  await test.step("filter machines and submit a real search", async () => {
    await machine(page, "desktop");
    await expect(page.locator('main a[href^="#/chat/"]')).toHaveCount(1);
    await expect(page.locator('main a[href^="#/chat/"]')).toContainText("Other machine");
    await machine(page, "laptop");
    await expect(page.locator('main a[href^="#/chat/"]')).toHaveCount(1);
    if (!(await searchBox(page).isVisible()))
      await page.getByRole("button", { name: "Show search", exact: true }).click();
    const search = page.waitForResponse(
      (response) => new URL(response.url()).pathname === "/api/search",
    );
    await searchBox(page).fill("Browser acceptance");
    await searchBox(page).press("Enter");
    expect((await search).status()).toBe(200);
    await page.locator('main a[href^="#/chat/"]').first().click();
    await expect(page.locator("[data-message]").getByText(original, { exact: true })).toBeVisible();
    transcript = page.url();
  });

  await test.step("open retained attachments and follow saved memory evidence", async () => {
    const thumbnail = page.getByRole("button", { name: /Open .* full size/ });
    await expect(thumbnail).toBeVisible();
    await expect
      .poll(() =>
        thumbnail.locator("img").evaluate((image: HTMLImageElement) => image.naturalWidth),
      )
      .toBe(40);
    await thumbnail.click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    const attachment = page.getByRole("link", { name: "Download browser-notes.txt" });
    const download = page.waitForEvent("download");
    await attachment.click();
    expect((await download).suggestedFilename()).toBe("browser-notes.txt");
    const message = await page.locator("[data-message]").first().getAttribute("data-message");
    const chat = decodeURIComponent(
      new URL(transcript).hash.split("?")[0]?.replace("#/chat/", "") ?? "",
    );
    expect(message).toBeTruthy();
    await service.memory(message ?? "", chat);
    await followRail(page, "Memory");
    await page.getByRole("link", { name: new RegExp(statement) }).click();
    await expect(page.getByText(/^Revision 1 \(current\)/)).toBeVisible();
    await page.getByRole("link", { name: "Open the message" }).first().click();
    await expect(page.locator("[data-message]").getByText(original, { exact: true })).toBeVisible();
    expect(await fitsViewport(page)).toBe(true);
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: info.outputPath("transcript.png"), fullPage: true });
  });

  await test.step("run PostgreSQL analytics and inspect chart evidence", async () => {
    const queried = page.waitForResponse(
      (response) => new URL(response.url()).pathname === "/api/insights/query",
    );
    await followRail(page, "Insights");
    await page
      .getByRole("navigation", { name: "Insights pages" })
      .getByRole("link", { name: "Overview", exact: true })
      .click();
    const response = await queried;
    expect(response.status(), await response.text()).toBe(200);
    await expect(page.getByRole("img", { name: "Conversations by week" })).toBeVisible();
    await page.getByText("Inspect chart values", { exact: true }).click();
    await page
      .getByRole("figure", { name: "Conversations by week" })
      .getByRole("button")
      .first()
      .click();
    await expect(
      page.getByRole("dialog").getByRole("link", { name: "Open conversation" }).first(),
    ).toBeVisible();
    await page.getByRole("button", { name: "Close evidence" }).click();
    expect(await fitsViewport(page)).toBe(true);
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: info.outputPath("insights.png"), fullPage: true });
  });

  await test.step("show a real outage, recover setup and receive new history after restart", async () => {
    await page.goto(transcript);
    await expect(page.locator("[data-message]").getByText(original, { exact: true })).toBeVisible();
    await page.locator("[data-message]").last().scrollIntoViewIfNeeded();
    await service.server.stop();
    const recovery = await context.newPage();
    try {
      await recovery.goto(`${service.url}/#/setup`);
      await expect(
        recovery.getByRole("region", { name: "Mash server" }).getByRole("alert"),
      ).toContainText("could not reach the Mash service");
      await expect(recovery.getByRole("button", { name: "Set up and index" })).toHaveCount(0);
      await expect(
        page.locator("[data-message]").getByText(original, { exact: true }),
      ).toBeVisible();
      await service.start();
      await service.index("laptop", true);
      await recovery.getByRole("button", { name: "Check again" }).click();
      await expect(recovery.getByText("Your Mash server is ready.")).toBeVisible();
      await expect(page.getByText(appended, { exact: true })).toBeVisible({ timeout: 30_000 });
      await expect(
        page.locator("[data-message]").getByText(original, { exact: true }),
      ).toBeVisible();
    } finally {
      await recovery.close();
    }
  });
  expect(errors).toEqual([]);
});
