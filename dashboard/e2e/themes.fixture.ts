import type { Page } from "@playwright/test";
import { route as fixtureRoute } from "./routes";

/** Wait for the app's initial service response after Vite's module compilation. */
export async function openStoredTopics(
  page: Page,
  tab: "themes" | "timeline" = "themes",
): Promise<void> {
  const ready = page.waitForResponse(
    (response) => new URL(response.url()).pathname === "/api/insights/status",
  );
  await page.goto(`/#/insights?tab=${tab}`);
  await ready;
}

export async function fixture(
  page: Page,
  longTitle = "",
  quality = false,
  legacy = false,
  clusterNoise = false,
  cloud: { terms: readonly string[]; legacy?: boolean } | null = null,
  historicalResult: boolean | number = false,
): Promise<void> {
  await page.addInitScript(() => {
    let change: ((event: MessageEvent) => void) | undefined;
    class Events {
      addEventListener(_name: string, handler: (event: MessageEvent) => void) {
        change = handler;
      }
      close() {}
    }
    Object.defineProperty(window, "EventSource", { value: Events });
    Object.defineProperty(window, "themeHistoryChanged", {
      value: () =>
        change?.(
          new MessageEvent("change", {
            data: JSON.stringify({ node: null, chats: [], all: true, records: true }),
          }),
        ),
    });
  });
  await fixtureRoute(page, "**/api/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/insights/status")
      return route.fulfill({
        json: { available: true, message: "Ready" },
      });
    if (path === "/api/insights/topics") {
      const body: unknown = route.request().postDataJSON();
      const response = await page.evaluate(async (body) => {
        const path = "/src/demo/storedTopics.ts";
        const { storedTopicFixture } = await import(/* @vite-ignore */ path);
        return storedTopicFixture(body, Date.now());
      }, body);
      return route.fulfill({ json: response });
    }
    if (["/api/insights/chats", "/api/insights/analysis", "/api/insights/reports"].includes(path)) {
      const body: unknown = route.request().postDataJSON();
      const response = await page.evaluate(
        async ({
          path,
          body,
          longTitle,
          quality,
          legacy,
          clusterNoise,
          cloud,
          historicalResult,
        }) => {
          const fixturePath = "/src/demo/themes.ts";
          const modelPath = "/src/lib/themes.ts";
          const fixtures = await import(/* @vite-ignore */ fixturePath);
          const { parseThemeOptions } = await import(/* @vite-ignore */ modelPath);
          const request = body as { action?: string; request?: unknown } | null;
          if (path.endsWith("/chats")) return fixtures.themeCatalogFixture(Date.now());
          const historical =
            request?.action === "get" && historicalResult
              ? (fixtures.themeSavedFixtures()[0] as
                  | { definition: { analysis: unknown } }
                  | undefined)
              : undefined;
          if (path.endsWith("/analysis") || historical) {
            const options = parseThemeOptions(historical?.definition.analysis ?? request?.request);
            let result = fixtures.themeFixture(options, Date.now());
            if (historical && typeof historicalResult === "number") {
              const scalePath = "/src/stories/clusterScaleFixture.ts";
              const { clusterScaleFixture } = await import(/* @vite-ignore */ scalePath);
              result = clusterScaleFixture(Date.now(), historicalResult);
            }
            if (cloud && result.topics?.length) {
              const cloudPath = "/src/demo/themeClouds.ts";
              const { themeCloudFixture } = await import(/* @vite-ignore */ cloudPath);
              const topic = result.topics[0];
              topic.terms = cloud.terms.map((term, index) => ({
                term,
                weight: (cloud.terms.length - index) / cloud.terms.length,
              }));
              const chart = themeCloudFixture(topic);
              if (cloud.legacy) {
                chart.vega = {
                  $schema: "https://vega.github.io/schema/vega/v5.json",
                  data: [
                    {
                      name: "words",
                      values: chart.vega.data[0].values,
                      transform: [
                        {
                          type: "wordcloud",
                          text: { field: "term" },
                          fontSize: { field: "weight" },
                        },
                      ],
                    },
                  ],
                  marks: [
                    {
                      type: "text",
                      encode: {
                        update: {
                          text: { field: "term" },
                          fill: { signal: "cloudColor || '#f0be3c'" },
                        },
                      },
                    },
                  ],
                };
              }
              result.charts[`wordcloud:${topic.id}`] = chart;
            }
            if (clusterNoise && options.action === "clusters" && result.membership.length) {
              result.membership[0].cluster_id = null;
              result.membership[0].ungrouped_reason = "density_noise";
              result.ungrouped_count = 1;
              result.charts.map.rows[0][2] = null;
              result.charts.map.rows[0][3] = "Ungrouped";
            }
            if (quality) {
              result.preparation_changes = {
                runtime_notices: options.controls?.exclude_runtime_notices ? 4 : 0,
              };
              const representative = result.units?.[result.topics?.length];
              if (representative) {
                representative.title = "Selected representative";
                result.units[0].title = "Highest mixture member";
                for (const topic of result.topics)
                  topic.representative_units = [representative.ref];
              }
            }
            if (longTitle && result.units?.length) result.units[0].title = longTitle;
            return historical
              ? { reports: [{ ...historical, result, needs_refresh: false }], deleted: null }
              : result;
          }
          if (request?.action === "list" && legacy && fixtures.themeSavedFixtures().length === 0) {
            fixtures.themeDemo(
              path,
              {
                action: "save",
                definition: {
                  name: "Older saved view",
                  collection: "Themes",
                  scope: "local",
                  analysis: {
                    action: typeof historicalResult === "number" ? "clusters" : "topics",
                    unit: "chat",
                    text: "user",
                    selection: {},
                    topic_count: 8,
                    group_count: "auto",
                    seed: 0,
                  },
                  sql: null,
                  parameters: {},
                  period: null,
                  time_zone: "UTC",
                  chart: null,
                  show_legend: true,
                  refresh: "manual",
                },
              },
              Date.now(),
            );
          }
          if (request?.action === "list")
            return { reports: fixtures.themeSavedFixtures(), deleted: null };
          return (
            fixtures.themeDemo(path, request, Date.now())?.body ?? { reports: [], deleted: null }
          );
        },
        { path, body, longTitle, quality, legacy, clusterNoise, cloud, historicalResult },
      );
      return route.fulfill({ json: response });
    }
    if (path === "/api/insights/time-zone")
      return route.fulfill({ json: { time_zone: "UTC", source: "configured" } });
    if (path === "/api/session")
      return route.fulfill({ json: { required: false, signed_in: false } });
    if (path === "/api/setup") return route.fulfill({ status: 404 });
    if (path === "/api/chats")
      return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
    return route.fulfill({ json: {} });
  });
}
