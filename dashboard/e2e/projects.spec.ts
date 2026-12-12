import { expect, type Page } from "@playwright/test";
import { recordFixture } from "./record-fixtures";
import { route, test } from "./routes";

// The Projects page and a project's page: rows with their counts, folders in
// no project as one quiet line, and the changes the page sends through
// /api/projects/change, each against the projects it read. A stale page is
// refused and nothing is sent again; a move is previewed and its confirm
// names the preview.

const hour = 3_600_000;
const chat = (id: string, project: string, key: string, name: string, node = "laptop") => ({
  chat_id: id,
  provider: "codex",
  title: `Work on ${id}`,
  node_id: node,
  project,
  project_key: key,
  project_name: name,
  updated_at: Date.now() - hour,
});
const chats = [
  chat("atlas-1", "/home/sam/code/atlas", "github.com/acme/atlas", "Atlas"),
  chat("atlas-2", "/home/sam/wt/fix", "github.com/acme/atlas", "Atlas"),
  chat("atlas-3", "/home/sam/wt/login", "github.com/acme/atlas", "Atlas"),
  chat("beacon-1", "/home/sam/code/beacon", "github.com/acme/beacon", "beacon"),
  chat("tmp-1", "/home/sam/tmp", "laptop:/home/sam/tmp", "tmp"),
];
const projects = {
  revision: "r1",
  editable: true,
  projects: [
    {
      key: "github.com/acme/atlas",
      name: "Atlas",
      colour: "chart-2",
      icon: "rocket",
      aliases: [
        {
          identifier: { kind: "repository", address: "github.com/sam/atlas" },
          source: "detected",
          created_at: 1,
        },
      ],
      chats: 3,
      records: 1,
    },
  ],
};
const record = {
  ...recordFixture("rec_atlas", "decision"),
  project: { key: "github.com/acme/atlas", name: "Atlas", colour: "chart-2", icon: "rocket" },
};

async function mock(page: Page, refuse = false) {
  const sent: Record<string, unknown>[] = [];
  await route(page, "**/api/**", (fixture) => {
    const request = fixture.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/chats")
      return fixture.fulfill({ json: { local_node: "laptop", truncated: false, chats } });
    if (url.pathname === "/api/projects") return fixture.fulfill({ json: projects });
    if (url.pathname === "/api/projects/choices")
      return fixture.fulfill({ json: { pinned: [], hidden: [], editable: true } });
    if (url.pathname === "/api/records")
      return fixture.fulfill({ json: { records: [record], next_offset: null } });
    if (url.pathname === "/api/insights/time-zone")
      return fixture.fulfill({ json: { time_zone: "UTC" } });
    if (url.pathname === "/api/projects/change") {
      const body = request.postDataJSON() as Record<string, unknown>;
      sent.push(body);
      if (refuse)
        return fixture.fulfill({
          status: 409,
          json: {
            error: { kind: "conflict", message: "The projects changed since this page read them." },
          },
        });
      const move = body.move as { confirm?: string } | null;
      if (move)
        return fixture.fulfill({
          json: {
            moved: {
              to: { kind: "personal" },
              records: [
                {
                  node_id: "laptop",
                  id: "rec_atlas",
                  kind: "decision",
                  scope: { kind: "repository", identity: "github.com/acme/atlas" },
                  revision: 1,
                },
              ],
              decisions: 1,
              preferences: 0,
              notes: 0,
              elsewhere: 0,
              revision: "preview-1",
              moved: Boolean(move.confirm),
            },
          },
        });
      return fixture.fulfill({ json: { changed: { changed: true } } });
    }
    return fixture.fulfill({ status: 404, json: { error: { message: "Not in this fixture" } } });
  });
  return sent;
}

test("projects are rows, and a folder in none joins one against the projects read", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const sent = await mock(page);
  await page.goto("/#/projects");
  const rows = page.locator(".prow .prow-n b");
  await expect(rows).toHaveText(["Atlas", "beacon"]);
  await expect(page.locator(".prow").first()).toContainText("3 chats · 1 memory");
  // The folder in no project waits in one line until it is opened.
  const line = page.getByRole("button", { name: "1 folder is not in a project" });
  await expect(page.getByText("/home/sam/tmp")).toHaveCount(0);
  await line.click();
  await page.getByRole("button", { name: "Add to a project" }).click();
  await page.getByRole("combobox", { name: "Project to join" }).click();
  await page.getByRole("option", { name: "Atlas" }).click();
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(sent).toEqual([
    {
      revision: "r1",
      move: null,
      change: {
        action: "join",
        identifier: { kind: "folder", node_id: "laptop", path: "/home/sam/tmp" },
        project: { kind: "repository", address: "github.com/acme/atlas" },
      },
    },
  ]);
});

test("a project's page renames, lists what it is known by, and detaches", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const sent = await mock(page);
  await page.goto("/#/project?name=github.com%2Facme%2Fatlas");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Atlas");
  // Worktrees beside one another read as one row.
  await expect(page.getByText("2 worktrees under /home/sam/wt")).toBeVisible();
  await expect(page.getByText("Earlier address · Found automatically")).toBeVisible();
  await page.getByRole("button", { name: "Rename or restyle" }).click();
  await page.getByRole("textbox", { name: "Name" }).fill("Atlas web");
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(sent.at(-1)).toMatchObject({
    revision: "r1",
    change: { action: "describe", name: "Atlas web", colour: "chart-2", icon: "rocket" },
  });
  await page.getByRole("button", { name: "Detach github.com/sam/atlas" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Detach" }).click();
  expect(sent.at(-1)).toEqual({
    revision: "r1",
    move: null,
    change: {
      action: "detach",
      identifier: { kind: "repository", address: "github.com/sam/atlas" },
    },
  });
});

test("a move is previewed, then confirmed against the preview", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const sent = await mock(page);
  await page.goto("/#/project?name=github.com%2Facme%2Fatlas");
  await page.getByRole("button", { name: "Move memories" }).click();
  await page.getByRole("combobox", { name: "Move to" }).click();
  await page.getByRole("option", { name: "No project (yours everywhere)" }).click();
  await page.getByRole("button", { name: "Preview" }).click();
  await expect(page.getByText("1 decision from Atlas to no project.")).toBeVisible();
  await page.getByRole("button", { name: "Move 1" }).click();
  await expect(page.getByText("1 decision moved to no project.", { exact: false })).toBeVisible();
  expect(sent.map((body) => (body.move as { confirm?: string }).confirm ?? null)).toEqual([
    null,
    "preview-1",
  ]);
});

test("a page that is out of date is told so and sends nothing again", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const sent = await mock(page, true);
  await page.goto("/#/project?name=github.com%2Facme%2Fatlas");
  await page.getByRole("button", { name: "Rename or restyle" }).click();
  await page.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("alert")).toContainText("Reload and try again.");
  await expect(page.getByRole("dialog")).toBeVisible();
  expect(sent).toHaveLength(1);
});
