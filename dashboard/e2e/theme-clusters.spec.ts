import { readFile } from "node:fs/promises";
import { expect } from "@playwright/test";
import { findPoint, mapReady } from "./mapPoints";
import { test } from "./routes";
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
  const map = page.locator(".cluster-map");
  const stage = await mapReady(map);
  await expect(map.locator("canvas")).toHaveCount(1);
  const count = Number(await stage.getAttribute("data-points"));
  expect(count).toBeGreaterThan(1);
  // The map is drawn with WebGL; its SVG export is the whole map drawn by Vega.
  const downloaded = page.waitForEvent("download");
  await page.getByRole("button", { name: "SVG", exact: true }).click();
  const exported = await (await downloaded).path();
  const svg = await readFile(exported, "utf8");
  expect(svg).toContain('id="mash-provenance"');
  expect(svg.match(/role="graphics-symbol"/g)?.length).toBeGreaterThanOrEqual(count);
  // Both layouts draw the same chats.
  await page.getByRole("radio", { name: "Map", exact: true }).click();
  await mapReady(map);
  await expect(map.locator(".stage")).toHaveAttribute("data-points", String(count));
  await page.getByRole("radio", { name: "Groups", exact: true }).click();
  await mapReady(map);
  await expect(map.locator(".stage")).toHaveAttribute("data-points", String(count));
  await page.getByRole("switch", { name: "Show ungrouped", exact: true }).click();
  await expect(map.locator(".stage")).toHaveAttribute("data-points", String(count - 1));
  // A point is one chat, opened from its card, which also leads to its group.
  const point = await findPoint(page, map);
  await page.mouse.click(point.x, point.y);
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
  // The map names the group by its new name.
  await expect(
    map.locator(".stage .label").filter({ hasText: "Testing and reliability" }),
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
    await expect(map.locator(".stage")).toHaveAttribute("data-points", String(count - 1));
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    // The map fills its column.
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
  }
  await page.getByRole("button", { name: "Details", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText('layout="groups"');
  await expect(page.getByRole("dialog")).toContainText('projection="umap"');
  expect(errors).toEqual([]);
});
