import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("missing historical results never trigger retired fitting", async ({ page }) => {
  await fixture(page, "", false, true);
  const refreshes: string[] = [];
  page.on("request", (r) => {
    if (r.url().endsWith("/api/insights/reports") && r.postDataJSON()?.action === "refresh")
      refreshes.push("refresh");
  });
  await openStoredTopics(page);
  await page.getByRole("button", { name: "Historical saved analyses" }).click();
  await expect(page.getByRole("heading", { name: "Older saved view" })).toBeVisible();
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.getByText(/historical result is unavailable/)).toBeVisible();
  expect(refreshes).toEqual([]);
});
test("explicit category analysis remains available", async ({ page }) => {
  await fixture(page);
  await openStoredTopics(page);
  await page.getByRole("button", { name: "Use my categories", exact: true }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add category" })).toBeVisible();
  await page.getByRole("button", { name: "Add category" }).click();
  await page.getByRole("textbox", { name: "Name", exact: true }).fill("Search performance");
  await page
    .getByRole("textbox", { name: "Description", exact: true })
    .fill("Improving retrieval, indexing speed and storage.");
  await page.getByRole("button", { name: "Apply settings" }).click();
  const request = page.waitForRequest(
    (request) =>
      request.url().endsWith("/api/insights/analysis") &&
      request.postDataJSON()?.request?.action === "topics",
  );
  await page.getByRole("button", { name: "Match my categories" }).click();
  const input = (await request).postDataJSON();
  expect(input.request.action).toBe("topics");
  expect(input.request.controls.categories).toEqual([
    expect.objectContaining({ name: "Search performance" }),
  ]);
  await expect(page.getByRole("heading", { name: "Your categories" })).toBeVisible();
});

test("pre-existing NMF result still renders its original clouds and evidence", async ({ page }) => {
  await fixture(page, "", false, true, false, null, true);
  const fits: string[] = [];
  page.on("request", (request) => {
    if (request.url().endsWith("/api/insights/analysis")) fits.push("fit");
  });
  await openStoredTopics(page);
  await page.getByRole("button", { name: "Historical saved analyses" }).click();
  await expect(page.getByRole("heading", { name: "Older saved view" })).toBeVisible();
  await page.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
  await expect(page.locator(".cloud-plot svg")).toHaveCount(1);
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText(
    "Ad hoc topic and cluster fitting has retired.",
  );
  await expect(page.getByRole("heading", { name: "Your recurring themes" })).toBeVisible();
  expect(fits).toEqual([]);
});
