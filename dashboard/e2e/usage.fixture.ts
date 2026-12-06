import { expect, type Page } from "@playwright/test";
import type { InsightQuery, InsightResult } from "../src/lib/insights";

export interface Read {
  request: InsightQuery;
  result: InsightResult;
}

export async function fixture(page: Page, missing = false): Promise<Read[]> {
  const reads: Read[] = [];
  await page.addInitScript(() => {
    let change: ((event: MessageEvent) => void) | undefined;
    class Events {
      addEventListener(_name: string, handler: (event: MessageEvent) => void) {
        change = handler;
      }
      close() {}
    }
    Object.defineProperty(window, "EventSource", { value: Events });
    Object.defineProperty(window, "usageHistoryChanged", {
      value: () =>
        change?.(
          new MessageEvent("change", {
            data: JSON.stringify({ node: null, chats: [], all: true, records: true }),
          }),
        ),
    });
  });
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/insights/query") {
      const body: InsightQuery = request.postDataJSON();
      const response: InsightResult = await page.evaluate(async (body) => {
        const fixturePath = "/src/demo/usage.ts";
        const { usageDemo } = await import(/* @vite-ignore */ fixturePath);
        return usageDemo(body, Date.now());
      }, body);
      let result = response;
      if (missing) {
        const rows = body.sql.startsWith("/* usage:models */")
          ? [["Unknown model", "codex", 7, true]]
          : body.sql.startsWith("/* usage:turns */")
            ? [["codex", 3, 0, null, null]]
            : body.sql.startsWith("/* usage:tools */")
              ? [["Atlas", "Shell", 4, 0, null, null]]
              : response.rows;
        result = {
          ...response,
          rows,
          provenance: {
            ...response.provenance,
            excluded_undated_messages: 14,
            sources: response.provenance.sources.map((source) => ({
              ...source,
              coverage: "partial",
            })),
          },
        };
      }
      reads.push({ request: body, result });
      return route.fulfill({ json: result });
    }
    if (path === "/api/insights/status")
      return route.fulfill({ json: { available: true, message: "Ready" } });
    if (path === "/api/insights/reports")
      return route.fulfill({ json: { reports: [], deleted: null } });
    const response = await page.evaluate(
      async ({ url, method }) => {
        const fixturePath = "/src/demo/backend.ts";
        const { respond } = await import(/* @vite-ignore */ fixturePath);
        return respond(url, method, Date.now());
      },
      { url: request.url(), method: request.method() },
    );
    return route.fulfill({ status: response.status, json: response.body });
  });
  return reads;
}

export function mainReads(reads: readonly Read[], question = "usage"): Read[] {
  return reads.filter((read) => read.request.sql.startsWith(`/* usage:${question} */`));
}

export async function ready(page: Page): Promise<void> {
  await expect(
    page.getByRole("region", { name: "Prompts over time", exact: true }).locator("svg"),
  ).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Session spans", exact: true }).locator("svg"),
  ).toBeVisible();
}
