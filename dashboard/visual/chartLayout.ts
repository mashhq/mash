import type { Page } from "@playwright/test";

/** Freeze cloud placement independently of responsive rerenders in screenshot tests. */
export async function seedChartLayout(page: Page): Promise<void> {
  await page.addInitScript(() => {
    Math.random = () => 0.5;
  });
}
