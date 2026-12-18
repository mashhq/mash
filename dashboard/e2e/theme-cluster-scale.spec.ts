import { expect } from "@playwright/test";
import { test } from "./routes";
import { fixture, openStoredTopics } from "./themes.fixture";

test("empty selected scope stays empty rather than fitting a new catalog", async ({ page }) => {
  await fixture(page);
  await openStoredTopics(page);
  await expect(page.getByText(/selected turns processed/)).toBeVisible();
  await page.getByRole("textbox", { name: "Project", exact: true }).fill("no-such-project");
  const request = page.waitForRequest(
    (r) =>
      r.url().endsWith("/api/insights/topics") &&
      r.postDataJSON()?.selection?.projects?.[0] === "no-such-project",
  );
  await page.getByRole("button", { name: "Read topics", exact: true }).click();
  expect((await request).postDataJSON()).toEqual({
    selection: expect.objectContaining({ projects: ["no-such-project"] }),
  });
  await expect(page.getByText("No stored topics cover this selection yet.")).toBeVisible();
  await expect(page.getByRole("region", { name: "Topic map" })).toHaveCount(0);
});
