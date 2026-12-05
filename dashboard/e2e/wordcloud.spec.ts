import { expect, test } from "@playwright/test";
import { cloudPhrases } from "../src/stories/wordcloudFixture";
import { fixture } from "./themes.fixture";

for (const legacy of [false, true]) {
  test(`all measured phrases survive phone resizing in ${legacy ? "historical" : "current"} clouds`, async ({
    page,
  }) => {
    await fixture(page, "", false, false, false, { terms: cloudPhrases, legacy });
    await page.goto("/#/insights?tab=themes");
    await page.getByRole("button", { name: "See themes", exact: true }).click();
    const words = page.locator(".cloud-plot .cloud_words text");
    for (const width of [320, 390, 1280, 320, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await expect
        .poll(() =>
          page.locator(".cloud-plot figure").evaluate((figure) => {
            const svg = figure.querySelector("svg");
            return svg
              ? Math.abs(Number(svg.getAttribute("width")) - figure.clientWidth)
              : Infinity;
          }),
        )
        .toBeLessThanOrEqual(1);
      await expect(words).toHaveText(cloudPhrases);
      const measurements = await words.evaluateAll((elements) =>
        elements.map((element) => {
          const bounds = element.getBoundingClientRect();
          const svg = element.closest("svg")?.getBoundingClientRect();
          return {
            size: Number.parseFloat(getComputedStyle(element).fontSize),
            contained: Boolean(
              svg &&
                bounds.width > 0 &&
                bounds.height > 0 &&
                bounds.left >= svg.left - 1 &&
                bounds.right <= svg.right + 1 &&
                bounds.top >= svg.top - 1 &&
                bounds.bottom <= svg.bottom + 1,
            ),
          };
        }),
      );
      expect(
        measurements.every((entry) => entry.contained && entry.size >= 10),
        JSON.stringify({ width, measurements }),
      ).toBe(true);
      const sizes = measurements.map((entry) => entry.size);
      expect(sizes).toEqual([...sizes].sort((a, b) => b - a));
      await expect(page.locator(".cloud-plot")).not.toContainText("Cloud could not fit");
    }
    await words.first().click();
    await expect(page.locator(".term-detail")).toContainText(cloudPhrases[0] ?? "");
  });
}

test("an unplaceable cloud discloses its weighted alternative and keeps complete values", async ({
  page,
}) => {
  const terms = cloudPhrases.map((term) => `${term} ${"extended description ".repeat(12)}`);
  await fixture(page, "", false, false, false, { terms });
  await page.setViewportSize({ width: 320, height: 900 });
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  const plot = page.locator(".cloud-plot");
  await expect(plot).toContainText("Cloud could not fit every term.");
  await expect(plot).toContainText("long labels shortened");
  const words = plot.locator(".fallback_words text");
  await expect(words).toHaveCount(25);
  const labels = await words.evaluateAll((elements) =>
    elements.map((element) => element.getAttribute("aria-label")?.split(", association")[0]),
  );
  expect(labels).toEqual(terms);
  const sizes = await words.evaluateAll((elements) =>
    elements.map((element) => Number.parseFloat(getComputedStyle(element).fontSize)),
  );
  expect(sizes).toEqual([...sizes].sort((a, b) => b - a));
  await page.getByText("Inspect chart values", { exact: true }).click();
  await expect(plot.locator(".values button")).toHaveCount(25);
  await expect(plot.locator(".values button").first()).toContainText(terms[0] ?? "");
});
