import { expect, type Page } from "@playwright/test";
import type { BuilderRequest } from "../src/lib/insightBuilder";
import type { InsightResult } from "../src/lib/insights";
import type { UsageQuestion } from "../src/lib/usageQueries";
import { route as fixtureRoute } from "./routes";

export interface Read {
  request: BuilderRequest;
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
  await fixtureRoute(page, "**/api/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/insights/builder/query") {
      const body: { request: BuilderRequest } = request.postDataJSON();
      const response: InsightResult = await page.evaluate(async (body) => {
        const fixturePath = "/src/demo/usage.ts";
        const { usageDemo } = await import(/* @vite-ignore */ fixturePath);
        return usageDemo(body, Date.now());
      }, body.request);
      let result = response;
      if (missing) {
        const rows = matchesQuestion(body.request, "models")
          ? [["Unknown model", "codex", 7, true]]
          : matchesQuestion(body.request, "turns")
            ? [["codex", 3, 0, null, null]]
            : matchesQuestion(body.request, "tools")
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
      reads.push({ request: body.request, result });
      return route.fulfill({
        json: {
          version: 1,
          result,
          timing_ms: { queue: 0, database: 0, total: 0 },
          advice: [],
        },
      });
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

export function matchesQuestion(request: BuilderRequest, question: UsageQuestion): boolean {
  const firstMeasure: Record<UsageQuestion, string> = {
    usage: "prompts",
    models: "model_messages",
    responses: "responses",
    turns: "turns",
    sessions: "sessions",
    tools: "tool_calls",
  };
  return !request.evidence && request.measures[0]?.name === firstMeasure[question];
}

export function mainReads(reads: readonly Read[], question: UsageQuestion = "usage"): Read[] {
  return reads.filter((read) => matchesQuestion(read.request, question));
}

export async function ready(page: Page): Promise<void> {
  await expect(
    page
      .getByRole("region", { name: "Prompts over time", exact: true })
      .getByRole("img", { name: "Prompts over time" }),
  ).toBeVisible();
  await expect(
    page
      .getByRole("region", { name: "Session spans", exact: true })
      .getByRole("img", { name: "Session spans" }),
  ).toBeVisible();
}
