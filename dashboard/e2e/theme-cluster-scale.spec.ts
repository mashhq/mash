import { expect } from "@playwright/test";
import { mapReady } from "./mapPoints";
import { test } from "./routes";
import { fixture } from "./themes.fixture";

test("saved cluster panels are drawn on one canvas at every width", async ({ page }) => {
  await fixture(page);
  await page.route("**/api/insights/analysis", async (route) => {
    if (route.request().postDataJSON().request.action !== "clusters") return route.fallback();
    const result = await page.evaluate(async () => {
      const path = "/src/stories/clusterSpreadFixture.ts";
      const { clusterSpreadFixture } = await import(/* @vite-ignore */ path);
      return clusterSpreadFixture(Date.now());
    });
    await route.fulfill({ json: result });
  });
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "Find related chats", exact: true }).click();
  await expect(page.getByText("arranged by group membership", { exact: false })).toBeVisible();
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 844 });
    // Every chat is drawn on one canvas that fills its column; mapLayout.test.ts
    // checks that the groups are compact and apart.
    const map = page.locator(".cluster-map");
    const stage = await mapReady(map);
    await expect(stage).toHaveAttribute("data-points", "8");
    await expect(map.locator("canvas")).toHaveCount(1);
    await expect
      .poll(() =>
        map.evaluate(
          (element) =>
            Math.abs(
              (element.querySelector("canvas")?.getBoundingClientRect().width ?? 0) -
                (element.parentElement?.clientWidth ?? 0),
            ) < 2,
        ),
      )
      .toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  }
});
