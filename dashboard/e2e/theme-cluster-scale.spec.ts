import { expect, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

test("saved cluster panels become compact separated groups on one canvas", async ({ page }) => {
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
    const points = page.locator(".chart svg .chat_points path");
    await expect(points).toHaveCount(8);
    await expect(page.locator(".chart svg")).toHaveCount(1);
    await expect(page.locator(".chart svg .role-scope.cell")).toHaveCount(0);
    await expect
      .poll(async () =>
        page
          .locator(".chart svg")
          .evaluate(
            (svg) =>
              Math.abs(
                svg.getBoundingClientRect().width -
                  (svg.parentElement?.parentElement?.clientWidth ?? 0),
              ) < 2,
          ),
      )
      .toBe(true);
    const groups = await points.evaluateAll((elements) => {
      const groups: Record<string, { x: number; y: number; row: number }[]> = {};
      for (const element of elements) {
        const datum = (
          element as unknown as { __data__: { datum: { cluster_id: string; __mash_row: number } } }
        ).__data__.datum;
        const box = element.getBoundingClientRect();
        const group = groups[datum.cluster_id] ?? [];
        groups[datum.cluster_id] = group;
        group.push({
          x: box.x + box.width / 2,
          y: box.y + box.height / 2,
          row: datum.__mash_row,
        });
      }
      return Object.values(groups);
    });
    expect(groups).toHaveLength(2);
    const [first, second] = groups;
    if (!first || !second) throw new Error("Missing groups");
    expect(first).toHaveLength(4);
    expect(second).toHaveLength(4);
    const distance = (a: { x: number; y: number }, b: { x: number; y: number }) =>
      Math.hypot(a.x - b.x, a.y - b.y);
    const within = Math.max(
      ...groups.flatMap((group) => group.flatMap((a) => group.map((b) => distance(a, b)))),
    );
    const between = Math.min(...first.flatMap((a) => second.map((b) => distance(a, b))));
    expect(within).toBeGreaterThan(5);
    expect(between).toBeGreaterThan(within);
    expect(new Set(groups.flat().map((point) => point.row)).size).toBe(8);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  }
});
