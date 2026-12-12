import { expect } from "@playwright/test";
import { route, test } from "./routes";

// Typed references: beside a chat, one quiet line summing up the pull
// requests, issues, commits and files it touched, opening to the list; each
// leads to its page, which lists every chat that touched it with how, and
// each way the chat touched it leads to the message that shows it.
const started = Date.UTC(2026, 11, 9, 13, 0);
const store = "github.com/harbor-goods/storefront";
const mobile = "github.com/harbor-goods/mobile-app";
const row = (id: string, node: string, minutes: number) => ({
  chat_id: id,
  node_id: node,
  provider: "codex",
  title: `${id} fixture chat`,
  project: "/work/storefront",
  created_at: started + minutes * 60_000,
  updated_at: started + (minutes + 10) * 60_000,
});
const reference = (
  kind: string,
  key: string,
  relation: string,
  message: string,
  repository = store,
) => ({ kind, key, relation, message_id: message, repository });

const asked: URLSearchParams[] = [];
test.beforeEach(async ({ page }) => {
  asked.length = 0;
  await route(page, "**/api/chats**", (r) =>
    r.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: [row("busy", "local", 0), row("quiet", "local", 30)],
      },
    }),
  );
  const messages = [0, 1, 2, 3].map((index) => ({
    id: `m${index}`,
    ordinal: index,
    role: index % 2 ? "assistant" : "user",
    content: `Message number ${index}.`,
    created_at: started + index * 60_000,
  }));
  await route(page, "**/api/chat?**", (r) => r.fulfill({ json: { message_count: 4, messages } }));
  // A linked message is read with the messages around it.
  await route(page, "**/api/view?**", (r) => r.fulfill({ json: { id: "m2", messages } }));
  await route(page, "**/api/chapters?**", (r) =>
    r.fulfill({ json: { chat_id: "busy", unit: "turns", basis: "similarity", chapters: [] } }),
  );
  await route(page, "**/api/records?**", (r) =>
    r.fulfill({ json: { records: [], next_offset: null } }),
  );
  await route(page, "**/api/references?**", (r) => {
    const params = new URL(r.request().url()).searchParams;
    asked.push(params);
    const references =
      params.get("id") === "busy"
        ? [
            reference("file", "e2e/checkout.spec.ts", "read", "m1"),
            reference("file", "e2e/checkout.spec.ts", "edited", "m2"),
            reference("commit", "8c41d07", "made", "m2"),
            reference("pull_request", `${store}#214`, "made", "m3"),
          ]
        : [];
    return r.fulfill({ json: { chat_id: params.get("id"), references } });
  });
  await route(page, "**/api/reference?**", (r) => {
    const params = new URL(r.request().url()).searchParams;
    asked.push(params);
    const file = params.get("kind") === "file";
    const chats = file
      ? [
          {
            ...row("busy", "local", 0),
            references: [reference("file", "e2e/checkout.spec.ts", "edited", "m2")],
          },
          {
            ...row("elsewhere", "laptop", 60),
            references: [reference("file", "e2e/checkout.spec.ts", "read", "x4", mobile)],
          },
        ]
      : [
          {
            ...row("busy", "local", 0),
            references: [reference("commit", "8c41d07", "made", "m2")],
          },
          {
            ...row("later", "laptop", 90),
            references: [reference("commit", "8c41d07aa", "mentioned", "y7")],
          },
        ];
    return r.fulfill({ json: { chats, next_offset: null } });
  });
});

test("a chat sums up what it touched and opens to the list", async ({ page }) => {
  await page.goto("/#/chat/busy?node=local");
  const section = page.locator(".refs");
  await expect(section.getByRole("heading", { name: "In this chat" })).toBeVisible();
  const line = section.getByText("Opened #214 · committed 8c41d07 · edited checkout.spec.ts");
  await expect(line).toBeVisible();
  expect(asked.at(-1)?.get("id")).toBe("busy");
  expect(asked.at(-1)?.get("node")).toBe("local");
  await line.click();
  const file = section.getByRole("link", { name: /checkout\.spec\.ts/ });
  await expect(file).toHaveAttribute(
    "href",
    `#/ref/file/${encodeURIComponent("e2e/checkout.spec.ts")}?repo=${encodeURIComponent(store)}`,
  );
  await expect(section.getByRole("link", { name: /#214/ })).toHaveAttribute(
    "href",
    `#/ref/pull_request/${encodeURIComponent(`${store}#214`)}`,
  );
  // The file was edited, then read before that: the stronger way comes first.
  const ways = section.locator("li").filter({ hasText: "checkout.spec.ts" }).locator(".how a");
  await expect(ways).toHaveText(["edited", "read"]);
  await ways.first().click();
  await expect(page).toHaveURL(/#\/chat\/busy\?node=local&message=m2$/);
  await expect(page.locator("#message-m2")).toHaveClass(/\bhit\b/);
});

test("a chat that named nothing shows no section", async ({ page }) => {
  await page.goto("/#/chat/quiet?node=local");
  await expect(page.locator("#message-m1")).toBeVisible();
  await expect.poll(() => asked.some((params) => params.get("id") === "quiet")).toBe(true);
  await expect(page.getByText("In this chat")).toHaveCount(0);
});

test("a commit's page lists every chat that touched it, oldest first", async ({ page }) => {
  await page.goto("/#/ref/commit/8c41d07");
  await expect(page.getByRole("heading", { name: "Commit 8c41d07" })).toBeVisible();
  expect(asked.at(-1)?.get("kind")).toBe("commit");
  expect(asked.at(-1)?.get("key")).toBe("8c41d07");
  const rows = page.locator(".chatrow");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText("busy fixture chat");
  await expect(rows.nth(0)).toContainText("committed 8c41d07");
  await expect(rows.nth(1)).toContainText("mentioned 8c41d07");
  // Each opens at the message that shows how, on its own machine.
  await expect(rows.nth(1)).toHaveAttribute("href", "#/chat/later?node=laptop&message=y7");
});

test("a file opened from a chat keeps to its repository until widened", async ({ page }) => {
  await page.goto(
    `/#/ref/file/${encodeURIComponent("e2e/checkout.spec.ts")}?repo=${encodeURIComponent(store)}`,
  );
  await expect(page.getByRole("heading", { name: "File e2e/checkout.spec.ts" })).toBeVisible();
  await expect(page.locator(".chatrow")).toHaveCount(1);
  await page.getByRole("link", { name: "every repository" }).click();
  await expect(page.locator(".chatrow")).toHaveCount(2);
  await expect(page.locator(".chatrow").nth(1)).toContainText("read in harbor-goods/mobile-app");
});
