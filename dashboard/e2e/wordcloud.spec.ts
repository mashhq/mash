import { expect } from "@playwright/test";
import { cloudPhrases } from "../src/stories/wordcloudFixture";
import { test } from "./routes";
import { fixture } from "./themes.fixture";

test("phone theme cards retain their six preview terms at actual card widths", async ({ page }) => {
  await page.addInitScript(() => {
    Math.random = () => 0.5;
  });
  await fixture(page);
  await page.setViewportSize({ width: 390, height: 900 });
  await page.goto("/#/insights?tab=themes");
  await page.getByRole("button", { name: "See themes", exact: true }).click();
  const cards = page.locator(".cloud-thumbnail");
  await expect(cards.first().locator(".cloud_words text")).toHaveCount(6);
  for (const width of [390, 320, 1280, 390]) {
    await page.setViewportSize({ width, height: 900 });
    for (const card of await cards.all()) {
      await expect(card.locator(".cloud_words text")).toHaveCount(6);
      await expect(card.locator(".fallback_words text")).toHaveCount(0);
      await expect
        .poll(() =>
          card.locator("svg").evaluate((svg) => {
            const bounds = svg.getBoundingClientRect();
            return [...svg.querySelectorAll(".cloud_words text")].every((word) => {
              const box = word.getBoundingClientRect();
              return (
                box.left >= bounds.left - 1 &&
                box.right <= bounds.right + 1 &&
                box.top >= bounds.top - 1 &&
                box.bottom <= bounds.bottom + 1
              );
            });
          }),
        )
        .toBe(true);
    }
  }
});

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
  const displayed = await words.evaluateAll((elements) =>
    elements.map((element) => {
      const bounds = element.getBoundingClientRect();
      const svg = element.closest("svg")!.getBoundingClientRect();
      return {
        text: element.textContent ?? "",
        contained: bounds.left >= svg.left && bounds.right <= svg.right,
      };
    }),
  );
  expect(
    displayed.every(
      (entry, index) =>
        entry.contained &&
        entry.text.endsWith("…") &&
        (terms[index] ?? "").startsWith(entry.text.slice(0, -1)),
    ),
  ).toBe(true);
  const thumbnail = page.locator(".cloud-thumbnail").first();
  await expect(thumbnail.locator(".fallback_words text")).toHaveCount(6);
  await expect(thumbnail).toContainText("Cloud did not fit.");
  const narrowTextFits = await thumbnail.locator("svg").evaluate((svg) => {
    const bounds = svg.getBoundingClientRect();
    return [...svg.querySelectorAll("text")].every((text) => {
      const box = text.getBoundingClientRect();
      return box.left >= bounds.left && box.right <= bounds.right;
    });
  });
  expect(narrowTextFits).toBe(true);
  await page.getByText("Inspect chart values", { exact: true }).click();
  await expect(plot.locator(".values button")).toHaveCount(25);
  await expect(plot.locator(".values button").first()).toContainText(terms[0] ?? "");
});
