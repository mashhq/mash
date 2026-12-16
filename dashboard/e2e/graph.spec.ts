import { expect, type Page } from "@playwright/test";
import { route, test } from "./routes";

// The graph explorer: found from a search or opened from a chat's "Links",
// it draws one node's links read from the service, lists them in the side
// panel with the message each rests on, and grows one hop at a time. The
// service is answered here with made-up history.
const started = Date.UTC(2026, 11, 9, 13, 0);
const chat = { kind: "chat", scope: "local", key: "busy" };
const project = { kind: "project", scope: "", key: "github.com/harbor-goods/storefront" };
const file = {
  kind: "file",
  scope: "github.com/harbor-goods/storefront",
  key: "src/auth/session.ts",
};
const subject = { kind: "subject", scope: "", key: "s-postgres" };
const other = { kind: "chat", scope: "laptop", key: "later" };

const asked: URLSearchParams[] = [];

function around(params: URLSearchParams) {
  const key = params.get("key");
  if (key === project.key)
    return {
      focus: { ...project, label: "storefront", chats: 2 },
      nodes: [
        { ...chat, label: "Move sign-in to tokens", detail: "codex", at: started },
        { ...other, label: "Rotate the deploy keys", detail: "claude-code", at: started + 1 },
      ],
      edges: [
        { relation: "in_project", from: chat, to: project },
        { relation: "in_project", from: other, to: project },
      ],
      more: [{ relation: "in_project", kind: "chat", outward: false, shown: 2, total: 9 }],
      coverage: [],
    };
  return {
    focus: { ...chat, label: "Move sign-in to tokens", detail: "codex", at: started },
    nodes: [
      { ...project, label: "storefront", chats: 2 },
      { ...file, label: file.key, chats: 3 },
      { ...subject, label: "PostgreSQL", detail: "pg | Postgres", chats: 4 },
    ],
    edges: [
      { relation: "in_project", from: chat, to: project },
      {
        relation: "references",
        from: chat,
        to: file,
        detail: "edited",
        evidence: { node: "local", chat_id: "busy", message_id: "m2" },
      },
      {
        relation: "choice",
        from: chat,
        to: subject,
        detail: "technology",
        evidence: { node: "local", chat_id: "busy", message_id: "m1" },
      },
    ],
    more: [],
    coverage: [{ field: "chapter_notes", chats: 10, current: 4 }],
  };
}

async function serve(page: Page): Promise<void> {
  asked.length = 0;
  await route(page, "**/api/events**", (r) => r.abort());
  await route(page, "**/api/chats**", (r) =>
    r.fulfill({
      json: {
        local_node: "local",
        truncated: false,
        chats: [
          {
            chat_id: "busy",
            node_id: "local",
            provider: "codex",
            title: "Move sign-in to tokens",
            project: "/work/storefront",
            created_at: started,
            updated_at: started + 600_000,
          },
        ],
      },
    }),
  );
  await route(page, "**/api/graph/neighbourhood?**", (r) => {
    const params = new URL(r.request().url()).searchParams;
    asked.push(params);
    return r.fulfill({ json: around(params) });
  });
  await route(page, "**/api/graph/find?**", (r) =>
    r.fulfill({ json: { nodes: [{ ...subject, label: "PostgreSQL", chats: 4 }] } }),
  );
}

test.beforeEach(async ({ page }) => serve(page));

test("a search finds a starting point and the graph opens on it", async ({ page }) => {
  await page.goto("/#/graph");
  await expect(page.getByRole("heading", { name: "Start from something" })).toBeVisible();
  await page.getByRole("searchbox").fill("postg");
  await page.getByRole("button", { name: /PostgreSQL/ }).click();
  await expect(page).toHaveURL(/#\/graph\?kind=subject&in=&key=s-postgres$/);
  await expect.poll(() => asked.at(-1)?.get("key")).toBe("s-postgres");
  // Quiet by default: chapters are left out until asked for.
  expect(asked.at(-1)?.get("kinds")?.split(",")).not.toContain("chapter");
});

test("a chat's links are listed with their evidence and grow a hop at a time", async ({ page }) => {
  await page.goto(`/#/graph?kind=chat&in=local&key=busy`);
  const panel = page.getByRole("region", { name: "Links of Move sign-in to tokens" });
  await expect(panel.getByRole("heading", { name: "Move sign-in to tokens" })).toBeVisible();
  await expect(page.getByText("cover 4 of 10 chats")).toBeVisible();
  await expect(panel.getByRole("heading", { name: /Touched/ })).toBeVisible();
  await expect(panel.getByRole("button", { name: /session\.ts edited/ })).toBeVisible();
  await expect(
    panel.getByRole("link", { name: "The message this link rests on" }).first(),
  ).toHaveAttribute("href", /#\/chat\/busy\?node=local&message=m/);
  await panel.getByRole("button", { name: /storefront/ }).click();
  const projectPanel = page.getByRole("region", { name: "Links of storefront" });
  await projectPanel.getByRole("button", { name: "Expand" }).click();
  await expect.poll(() => asked.at(-1)?.get("key")).toBe(project.key);
  await expect(projectPanel.getByText("7 more not shown")).toBeVisible();
  await projectPanel.getByRole("button", { name: "Show more links" }).click();
  await expect.poll(() => asked.at(-1)?.get("limit")).toBe("50");
  await expect(projectPanel.getByRole("button", { name: /Rotate the deploy keys/ })).toBeVisible();
  await expect(projectPanel.getByRole("link", { name: "Open" })).toHaveAttribute(
    "href",
    `#/project?${new URLSearchParams({ name: project.key })}`,
  );
});

test("a chat's page leads to its links", async ({ page }) => {
  await route(page, "**/api/chat?**", (r) =>
    r.fulfill({
      json: {
        message_count: 1,
        messages: [{ id: "m1", ordinal: 0, role: "user", content: "Hello.", created_at: started }],
      },
    }),
  );
  await page.goto("/#/chat/busy?node=local");
  await page.getByRole("link", { name: "Links" }).click();
  await expect(page).toHaveURL(/#\/graph\?kind=chat&in=local&key=busy$/);
  await expect(page.getByRole("region", { name: "Links of Move sign-in to tokens" })).toBeVisible();
});

test("on a phone the links sit under the drawing", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`/#/graph?kind=chat&in=local&key=busy`);
  const panel = page.getByRole("region", { name: "Links of Move sign-in to tokens" });
  await expect(panel).toBeVisible();
  const drawing = await page.locator(".gc").boundingBox();
  const list = await panel.boundingBox();
  expect(drawing && list && list.y > drawing.y + drawing.height - 1).toBe(true);
});
