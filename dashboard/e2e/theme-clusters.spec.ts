import { expect, test } from "@playwright/test";
import { fixture } from "./themes.fixture";

test("cluster groups preserve evidence, names and coordinates across views and phone resize", async ({
  page,
}) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await fixture(page, "", false, false, true);
  await page.goto("/#/insights?tab=themes");
  const request = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      request.postDataJSON().request.action === "clusters",
  );
  await page.getByRole("button", { name: "Find related chats", exact: true }).click();
  expect((await request).postDataJSON().request.controls).toMatchObject({
    cluster_algorithm: "auto",
    projection: "umap",
  });
  await expect(page.getByRole("radio", { name: "Groups", exact: true })).toHaveAttribute(
    "data-state",
    "on",
  );
  await expect(page.locator("figure svg")).toHaveCount(1);
  const points = page.locator(".chart svg path[role='graphics-symbol']");
  const count = await points.count();
  expect(count).toBeGreaterThan(1);
  const labels = await points.evaluateAll((elements) =>
    elements.map((element) => element.getAttribute("aria-label")).sort(),
  );
  await page.getByRole("radio", { name: "Map", exact: true }).click();
  await expect(points).toHaveCount(count);
  expect(
    await points.evaluateAll((elements) =>
      elements.map((element) => element.getAttribute("aria-label")).sort(),
    ),
  ).toEqual(labels);
  await page.getByRole("radio", { name: "Groups", exact: true }).click();
  await expect(points).toHaveCount(count);
  await page.getByRole("switch", { name: "Show ungrouped", exact: true }).click();
  await expect(points).toHaveCount(count - 1);
  await points.first().click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("link").first()).toHaveAttribute("href", /#\/chat\/.*node=/);
  const links = await dialog
    .getByRole("link")
    .evaluateAll((elements) => elements.map((element) => element.getAttribute("href")));
  await dialog.getByLabel("Display name", { exact: true }).fill("Testing and reliability");
  await dialog.getByRole("button", { name: "Rename", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(
    page.locator(".chart svg text").filter({ hasText: "Testing and reliability" }),
  ).toHaveCount(1);
  await page.getByRole("button", { name: /Testing and reliability.*chats/ }).click();
  expect(
    await page
      .getByRole("dialog")
      .getByRole("link")
      .evaluateAll((elements) => elements.map((element) => element.getAttribute("href"))),
  ).toEqual(links);
  await page.keyboard.press("Escape");
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: 844 });
    await expect(points).toHaveCount(count - 1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await expect
      .poll(async () => {
        const cells = await page
          .locator(".chart svg .role-scope.cell > g")
          .evaluateAll((elements) => elements.map((element) => element.getAttribute("transform")));
        return (
          cells.length > 0 &&
          (width === 390
            ? cells.every((transform) => transform?.startsWith("translate(0,"))
            : cells.some((transform) => !transform?.startsWith("translate(0,")))
        );
      })
      .toBe(true);
  }
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText('layout="groups"');
  await expect(page.getByRole("dialog")).toContainText('projection="umap"');
  expect(errors).toEqual([]);
});
