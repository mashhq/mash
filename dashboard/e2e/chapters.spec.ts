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

test("Summarize has Mashy name the chapters, once pressed", async ({ page }) => {
  await route(page, "**/api/assistant?**", (r) =>
    r.fulfill({ json: { enabled: true, model: "fixture/model" } }),
  );
  const asked: unknown[] = [];
  await route(page, "**/api/chapters/summarize", (r) => {
    asked.push(r.request().postDataJSON());
    if (asked.length === 1) {
      return r.fulfill({
        status: 400,
        json: {
          error: {
            kind: "configuration",
            message: "The model request failed. It was not retried.",
            retryable: false,
          },
        },
      });
    }
    const titles = ["Fixing sign-out", "Moving the mobile app", "Checking the release"];
    return r.fulfill({
      json: {
        chat_id: "long",
        unit: "turns",
        basis: "similarity",
        summary:
          "Fixed sign-out, moved the mobile app onto the same tokens and checked the release.",
        chapters: [
          chapter(0, 99, "why does sign-out fail on the second device"),
          chapter(100, 219, "now move the mobile app onto the same tokens"),
          chapter(220, 299, "check the release workflow before tagging"),
        ].map((entry, index) => ({
          ...entry,
          title: titles[index],
          description: `What happened in part ${index + 1}.`,
        })),
      },
    });
  });
  await page.goto("/#/chat/long");
  const press = page.getByRole("button", { name: "Summarize" });
  await expect(press).toBeVisible();
  expect(asked).toHaveLength(0);
  await press.click();
  // A failure keeps nothing and is never retried by the page.
  await expect(page.getByRole("alert").filter({ hasText: "It was not retried." })).toBeVisible();
  expect(asked).toEqual([{ id: "long", node: "local" }]);
  await press.click();
  await expect(page.getByText("Fixed sign-out, moved the mobile app")).toBeVisible();
  const list = page.getByRole("list").filter({ hasText: "Fixing sign-out" });
  await expect(list.getByRole("button").nth(1)).toContainText("Moving the mobile app");
  await expect(list.getByRole("button").nth(1)).toContainText("What happened in part 2.");
  await expect(list.getByRole("button").nth(1)).toContainText("Dec 9, 14:40 · 60 turns");
  await expect(press).toHaveCount(0);
  expect(asked).toHaveLength(2);
});

test("without Mashy no Summarize is offered", async ({ page }) => {
  await page.goto("/#/chat/long");
  await expect(page.getByRole("list").filter({ hasText: "50 turns" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Summarize" })).toHaveCount(0);
});

test("a search match names the chapter it is in, when Mash had the chat's chapters", async ({
  page,
}) => {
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
  let title: string | undefined;
  await route(page, "**/api/search?**", (r) =>
    r.fulfill({
      json: {
        query: "tokens",
        unit: "chats",
        results: [match("long", { ...second, ...(title ? { title } : {}) }), match("short")],
        next_offset: null,
      },
    }),
  );
  await page.goto("/#/search?q=tokens");
  const long = page.getByRole("link", { name: /long fixture chat/ });
  await expect(long).toContainText("Dec 9, 14:40 · chapter 2 of 3");
  await expect(page.getByRole("link", { name: /short fixture chat/ })).not.toContainText("chapter");
  // Once Mashy has named it, the name takes the start's place.
  title = "Moving the mobile app";
  await page.goto("/#/search?q=mobile");
  await expect(long).toContainText("Moving the mobile app · chapter 2 of 3");
});
