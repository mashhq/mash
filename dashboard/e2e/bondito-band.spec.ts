import { expect, test } from "@playwright/test";

test("Bondito adds one band beside the selected chat on Home", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1440, height: 900 });
  const response = await page.goto("http://127.0.0.1:8000/#/");
  expect(response?.ok()).toBe(true);

  const home = page.getByRole("region", { name: "Home", exact: true });
  await expect(home).toBeVisible({ timeout: 15_000 });
  const chat = home.getByRole("button", { name: /Pick up mobile sign-in in Codex/ });
  await chat.click();
  await expect(chat).toHaveAttribute("aria-pressed", "true");

  const rail = page.getByRole("navigation", { name: "Main" });
  const toggle = rail.getByRole("button", { name: "Bondito", exact: true });
  const band = page.getByRole("region", { name: "Bondito", exact: true });
  const detail = page.locator(".home-detail");
  await expect(detail.getByRole("link", { name: "Open chat", exact: true })).toBeVisible();
  await expect(band).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(toggle).toHaveCSS("background-color", "rgb(231, 0, 1)");
  await expect(band).toHaveCount(1);
  await expect(band).toHaveCSS("border-inline-start-width", "1px");
  await expect(band.getByRole("heading", { name: "Bondito", exact: true })).toBeVisible();
  await expect(band.locator(".mashy-log")).toBeVisible();
  await expect(band.getByRole("link", { name: "Choose a model", exact: true })).toBeVisible();
  await expect(band.getByPlaceholder("Ask Bondito", { exact: true })).toBeDisabled();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator("#mashy-fab")).toHaveCount(0);
  await expect(page.locator(".resume-primary")).toHaveCount(1);

  const contentBox = await detail.boundingBox();
  const bandBox = await band.boundingBox();
  if (!contentBox || !bandBox) throw new Error("Missing detail or Bondito band");
  expect(Math.abs(contentBox.width - bandBox.width)).toBeLessThanOrEqual(1);
  expect(Math.abs(contentBox.x + contentBox.width - bandBox.x)).toBeLessThanOrEqual(1);

  await band.getByRole("button", { name: "Close Bondito" }).click();
  await expect(band).toHaveCount(0);
  await expect(toggle).toBeFocused();
});
