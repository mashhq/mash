import { expect } from "@playwright/test";
import { route, test } from "./routes";

// A long chat lists the places it moved on beside the transcript: each by
// where it sits, with the request that opened it quoted. A chapter jumps to
// its first message, read in place when it is not loaded yet, and the list
// marks the chapter being read. A chat without chapters shows no list.
const length = 300;
const message = (index: number) => ({
  id: `m${index}`,
  ordinal: index,
  role: index % 2 ? "assistant" : "user",
  content: `Message number ${index}. ${"A line of ordinary text. ".repeat(8)}`,
  created_at: Date.UTC(2026, 11, 9, 13, 0) + index * 60_000,
});
const chapter = (first: number, last: number, opening: string) => ({
  message_id: `m${first}`,
  first_ordinal: first,
  last_ordinal: last,
  messages: last - first + 1,
  turns: (last - first + 1) / 2,
  started_at: Date.UTC(2026, 11, 9, 13, 0) + first * 60_000,
  boundary: first ? "shift" : "start",
  opening,
});

test.beforeEach(async ({ page }) => {
  await route(page, "**/api/records?**", (r) =>
    r.fulfill({ json: { records: [], next_offset: null } }),
  );
  await route(page, "**/api/insights/time-zone**", (r) =>
    r.fulfill({ json: { time_zone: "UTC", source: "configured" } }),
  );
  await route(page, "**/api/chats**", (r) =>
    r.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: ["long", "short"].map((id) => ({
          chat_id: id,
          node_id: "local",
          provider: "codex",
          title: `${id} fixture chat`,
          project: "/work/project",
          updated_at: Date.now(),
        })),
      },
    }),
  );
  await route(page, "**/api/chat?**", (r) => {
    const url = new URL(r.request().url());
    const offset = Number(url.searchParams.get("offset"));
    const limit = Number(url.searchParams.get("limit"));
    const end = Math.min(length, offset + limit);
    r.fulfill({
      json: {
        message_count: length,
        messages: Array.from({ length: Math.max(0, end - offset) }, (_, index) =>
          message(offset + index),
        ),
      },
    });
  });
  await route(page, "**/api/view?**", (r) => {
    const id = new URL(r.request().url()).searchParams.get("id") ?? "m0";
    const at = Number(id.slice(1));
    const from = Math.max(0, at - 25);
    r.fulfill({
      json: {
        messages: Array.from({ length: Math.min(length, at + 26) - from }, (_, index) =>
          message(from + index),
        ),
      },
    });
  });
  await route(page, "**/api/chapters?**", (r) => {
    const id = new URL(r.request().url()).searchParams.get("id");
    r.fulfill({
      json: {
        chat_id: id,
        unit: "turns",
        basis: "similarity",
        chapters:
          id === "long"
            ? [
                chapter(0, 99, "why does sign-out fail on the second device"),
                chapter(100, 219, "now move the mobile app onto the same tokens"),
                chapter(220, 299, "check the release workflow before tagging"),
              ]
            : [],
      },
    });
  });
});

test("chapters jump to their first message and follow the reader", async ({ page }) => {
  await page.goto("/#/chat/long");
  const list = page.getByRole("list").filter({ hasText: "Dec 9, 13:00 · 50 turns" });
  await expect(list.getByRole("button")).toHaveCount(3);
  const first = list.getByRole("button").nth(0);
  await expect(first).toContainText("why does sign-out fail on the second device");
  // The chat opens at its end, in the last chapter.
  await expect(list.getByRole("button").nth(2)).toHaveAttribute("aria-current", "location");
  // The first chapter is not loaded yet: it is read around its first message.
  await first.click();
  await expect(page.locator("#message-m0")).toBeInViewport();
  await expect(first).toHaveAttribute("aria-current", "location");
});

test("a chat without chapters shows no list", async ({ page }) => {
  await page.goto("/#/chat/short");
  await expect(page.locator("#message-m299")).toBeInViewport();
  await expect(page.getByText("Where it moved on")).toHaveCount(0);
});

test("Summarize shows the annotation estimate, and the run's names appear when it ends", async ({
  page,
}) => {
  let started = false;
  const sent: string[] = [];
  const run = (state: string) => ({
    id: "run-1",
    state,
    annotator: "chat_facets",
    annotator_version: 1,
    model: "fixture/model",
    service: "models.example.com",
    started_at: Date.now(),
    planned: 1,
    done: state === "running" ? 0 : 1,
    failed: 0,
    excluded: 0,
    chapters_planned: 3,
    chapters_done: state === "running" ? 0 : 3,
    estimated_input_tokens: 9_000,
    estimated_output_tokens: 2_000,
    input_tokens: 0,
    output_tokens: 0,
  });
  await route(page, "**/api/annotations/run**", (r) =>
    r.fulfill({ json: started ? { enabled: true, run: run("finished") } : { enabled: true } }),
  );
  await route(page, "**/api/annotations/estimate", (r) => {
    sent.push("estimate");
    r.fulfill({
      json: {
        token: "estimate-1",
        annotator: "chat_facets",
        annotator_version: 1,
        model: "fixture/model",
        service: "models.example.com",
        selected: 1,
        to_annotate: 1,
        current: 0,
        failed_before: 0,
        excluded: 0,
        input_tokens: 9_000,
        output_tokens: 2_000,
        chapters: 3,
        chapters_kept: 0,
        note_input_tokens: 0,
        note_output_tokens: 0,
        cost_usd: 0.004,
        run_limit: 200,
        month_used: 0,
      },
    });
  });
  await route(page, "**/api/annotations/start", (r) => {
    sent.push("start");
    started = true;
    r.fulfill({ json: { enabled: true, run: run("running") } });
  });
  const titles = ["Fixing sign-out", "Moving the mobile app", "Checking the release"];
  await route(page, "**/api/chapters?**", (r) =>
    r.fulfill({
      json: {
        chat_id: "long",
        unit: "turns",
        basis: "similarity",
        ...(started
          ? {
              summary:
                "Fixed sign-out, moved the mobile app onto the same tokens and checked the release.",
            }
          : {}),
        chapters: [
          chapter(0, 99, "why does sign-out fail on the second device"),
          chapter(100, 219, "now move the mobile app onto the same tokens"),
          chapter(220, 299, "check the release workflow before tagging"),
        ].map((entry, index) =>
          started
            ? { ...entry, title: titles[index], description: `What happened in part ${index + 1}.` }
            : entry,
        ),
      },
    }),
  );
  await page.goto("/#/chat/long");
  const press = page
    .getByRole("heading", { name: /Where it moved on/ })
    .getByRole("button", { name: "Summarize" });
  await expect(press).toBeVisible();
  await press.click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("models.example.com");
  // Nothing is sent to a model until the estimate is confirmed.
  expect(sent).toEqual(["estimate"]);
  await dialog.getByRole("button", { name: "Annotate 1 chat" }).click();
  await expect(dialog).toHaveCount(0);
  expect(sent).toEqual(["estimate", "start"]);
  await expect(page.getByText("Fixed sign-out, moved the mobile app")).toBeVisible();
  const list = page.getByRole("list").filter({ hasText: "Fixing sign-out" });
  await expect(list.getByRole("button").nth(1)).toContainText("Moving the mobile app");
  await expect(list.getByRole("button").nth(1)).toContainText("What happened in part 2.");
  await expect(list.getByRole("button").nth(1)).toContainText("Dec 9, 14:40 · 60 turns");
  await expect(press).toHaveCount(0);
});

test("without the service's annotation no Summarize is offered", async ({ page }) => {
  await route(page, "**/api/annotations/run**", (r) => r.fulfill({ json: { enabled: false } }));
  await page.goto("/#/chat/long");
  await expect(page.getByRole("list").filter({ hasText: "50 turns" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Summarize" })).toHaveCount(0);
});

test("search opens the matched message from a compact row with chapter data", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const match = (id: string, chapter?: object) => ({
    chat_id: id,
    node_id: "local",
    provider: "codex",
    title: `${id} fixture chat`,
    project: "/work/project",
    updated_at: Date.now(),
    score: 1,
    matches: [
      {
        message_id: "m120",
        node_id: "local",
        snippet: "the mobile app tokens",
        ...(chapter ? { chapter } : {}),
      },
    ],
  });
  const second = {
    number: 2,
    count: 3,
    message_id: "m100",
    started_at: Date.UTC(2026, 11, 9, 14, 40),
  };
  await route(page, "**/api/search?**", (r) => {
    const query = new URL(r.request().url()).searchParams.get("q");
    const named = query === "mobile";
    return r.fulfill({
      json: {
        query,
        unit: "chats",
        results: [
          named
            ? match("named", { ...second, title: "Moving the mobile app" })
            : match("long", second),
          match("short"),
        ],
        next_offset: null,
      },
    });
  });
  for (const [query, chat] of [
    ["tokens", "long"],
    ["mobile", "named"],
  ] as const) {
    await page.goto(`/#/search?q=${query}`);
    const list = page.getByRole("region", { name: "Chats" });
    const long = list.getByRole("link", { name: new RegExp(`${chat} fixture chat`) });
    const short = list.getByRole("link", { name: /short fixture chat/ });
    await expect(long).toBeVisible();
    await expect(short).toBeVisible();
    await expect(long).not.toContainText(/chapter|Moving the mobile app/);
    await expect(short).not.toContainText("chapter");
    await expect(
      page.getByRole("complementary", { name: "Preview" }).getByRole("link", {
        name: "Open at this message",
      }),
    ).toHaveAttribute("href", `#/chat/${chat}?node=local&message=m120`);
  }
});
