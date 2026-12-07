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
  await expect(page.locator('.chart svg [role="graphics-symbol"]:not([aria-label])')).toHaveCount(
    0,
  );
  const points = page.locator(".chart svg path[role='graphics-symbol']");
  const count = await points.count();
  expect(count).toBeGreaterThan(1);
  const labels = await points.evaluateAll((elements) =>
    elements
      .map((element) => {
        const datum = (element as unknown as { __data__: { datum: Record<string, unknown> } })
          .__data__.datum;
        return JSON.stringify([datum.source_id, datum.chat_id, datum.turn_id, datum.__mash_row]);
      })
      .sort(),
  );
  await page.getByRole("radio", { name: "Map", exact: true }).click();
  await expect(points).toHaveCount(count);
  expect(
    await points.evaluateAll((elements) =>
      elements
        .map((element) => {
          const datum = (element as unknown as { __data__: { datum: Record<string, unknown> } })
            .__data__.datum;
          return JSON.stringify([datum.source_id, datum.chat_id, datum.turn_id, datum.__mash_row]);
        })
        .sort(),
    ),
  ).toEqual(labels);
  await page.getByRole("radio", { name: "Groups", exact: true }).click();
  await expect(points).toHaveCount(count);
  await page.getByRole("switch", { name: "Show ungrouped", exact: true }).click();
  await expect(points).toHaveCount(count - 1);
  await expect(page.locator('.chart svg [role="graphics-symbol"]:not([aria-label])')).toHaveCount(
    0,
  );
  await expect(page.locator(".chart svg .ungrouped_points")).toHaveAttribute(
    "aria-label",
    "Ungrouped items",
  );
  // A point is one chat, opened from its card, which also leads to its group.
  await points.first().click();
  const card = page.getByRole("complementary", { name: "Selected chat" });
  await expect(card.getByRole("link", { name: "Open chat" })).toHaveAttribute(
    "href",
    /#\/chat\/.*node=/,
  );
  await card.getByRole("button", { name: "View group", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("link").first()).toHaveAttribute("href", /#\/chat\/.*node=/);
  const links = await dialog
    .getByRole("link")
    .evaluateAll((elements) => elements.map((element) => element.getAttribute("href")));
  await dialog.getByLabel("Display name", { exact: true }).fill("Testing and reliability");
  await dialog.getByRole("button", { name: "Rename", exact: true }).click();
  await page.keyboard.press("Escape");
  await expect(
    page.locator(".chart svg .group_labels text").filter({ hasText: "Testing" }),
  ).toHaveCount(1);
  expect(
    await page
      .locator(".chart svg .group_labels text")
      .evaluateAll((elements) =>
        elements.map(
          (element) =>
            (element as unknown as { __data__: { datum: { __mash_label: string } } }).__data__.datum
              .__mash_label,
        ),
      ),
  ).toContain("Testing and reliability");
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
        return page
          .locator(".chart svg")
          .evaluate(
            (svg) =>
              Math.abs(
                svg.getBoundingClientRect().width -
                  (svg.parentElement?.parentElement?.clientWidth ?? 0),
              ) < 2,
          );
      })
      .toBe(true);
  }
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText('layout="groups"');
  await expect(page.getByRole("dialog")).toContainText('projection="umap"');
  expect(errors).toEqual([]);
});
