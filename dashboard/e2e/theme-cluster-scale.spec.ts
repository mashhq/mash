import { expect, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

test("saved cluster panels preserve relative spread on desktop and phone", async ({ page }) => {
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
  await expect(page.getByText("Groups share the same scale", { exact: false })).toBeVisible();
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 844 });
    await expect
      .poll(async () => {
        const cells = page.locator(".chart svg .role-scope.cell > g");
        return cells.evaluateAll(
          (elements) =>
            elements.length === 2 &&
            (innerWidth < 560
              ? elements.every((element) =>
                  element.getAttribute("transform")?.startsWith("translate(0,"),
                )
              : elements.some(
                  (element) => !element.getAttribute("transform")?.startsWith("translate(0,"),
                )),
        );
      })
      .toBe(true);
    const spans = await page.locator(".chart svg .role-scope.cell > g").evaluateAll((cells) =>
      cells.map((cell) => {
        const points = [...cell.querySelectorAll("path[role='graphics-symbol']")].map((point) => {
          const transform = point.getAttribute("transform") ?? "";
          const match = transform.match(/translate\(([^,]+),([^)]+)\)/);
          if (!match) throw new Error(`Missing point position ${transform}`);
          return [Number(match[1]), Number(match[2])];
        });
        return [0, 1].map((axis) => {
          const positions = points.map((point) => point[axis] ?? 0);
          return Math.max(...positions) - Math.min(...positions);
        });
      }),
    );
    expect(spans).toHaveLength(2);
    for (const axis of [0, 1]) {
      const compact = spans[0]?.[axis] ?? 0;
      const broad = spans[1]?.[axis] ?? 0;
      expect(broad).toBeGreaterThan(50);
      expect(compact / broad).toBeCloseTo(0.1, 5);
    }
  }
});
