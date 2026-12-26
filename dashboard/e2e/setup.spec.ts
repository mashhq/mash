import { expect, type Page, test } from "@playwright/test";
import type { Wire } from "../src/lib/routes";
import { fitsViewport } from "./shell";

const rangeNotice = /by when it was updated.*can include older messages/;

const readyServer: Wire["ServerConnection"] = {
  url: "http://127.0.0.1:8787",
  node: "fixture",
  group: "home",
  state: "ready",
  message: null,
};

const detected: Wire["FirstRun"] = {
  path: "/fixture/.mash/config.toml",
  revision: "",
  configured: false,
  editable: true,
  histories: {
    "claude-code": { roots: ["/fixture/.claude/projects"], indexed: true },
    codex: { roots: ["/fixture/.codex/sessions"], indexed: true },
  },
  since_days: 90,
  integrations: [
    { agent: "claude-code", installed: true, connected: false },
    { agent: "codex", installed: false, connected: false },
  ],
  server: readyServer,
  connected: true,
  index: { state: "idle" },
};

async function mockSetup(
  page: Page,
  initial: Wire["FirstRun"] = detected,
  agents: Wire["InitReport"]["agents"] = [],
) {
  let setup = initial;
  const posts: unknown[] = [];
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/services/access")
      return route.fulfill({ json: { authentication_required: false, local_node: "fixture" } });
    if (path === "/api/chats")
      return route.fulfill({ json: { local_node: "fixture", truncated: false, chats: [] } });
    if (path !== "/api/services/setup") return route.fulfill({ json: [] });
    if (request.method() === "GET") return route.fulfill({ json: setup });
    const sent: unknown = request.postDataJSON();
    posts.push(sent);
    const indexing =
      typeof sent === "object" && sent !== null && "index" in sent && sent.index === true;
    setup = {
      ...setup,
      configured: true,
      revision: "saved",
      index: indexing ? { state: "running" } : setup.index,
    };
    const done: Wire["FirstRunDone"] = {
      setup,
      report: {
        config: { path: setup.path, written: true, recorded_agents: [] },
        agents,
        next: [],
      },
    };
    return route.fulfill({ json: done });
  });
  return {
    posts,
    update: (change: Partial<Wire["FirstRun"]>) => {
      setup = { ...setup, ...change };
    },
  };
}

test("a first visit can confirm the detected setup in one click", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { posts, update } = await mockSetup(page);
  await page.goto("/");
  await expect(page).toHaveURL(/#\/setup$/);
  await expect(page.getByRole("heading", { name: "Set up Ragabond" })).toBeVisible();
  const review = page.getByRole("region", { name: "Set up Ragabond" });
  await expect(review).toContainText("Claude Code, Codex");
  await expect(review).toContainText("the last 90 days");
  await expect(review.getByText(rangeNotice)).toBeVisible();
  await expect(review.getByText("no agents", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Set up Bondito", exact: true })).toHaveAttribute(
    "href",
    "https://ragabond.ai/configuration/#the-dashboard-assistant",
  );
  await expect(page.getByText(/with your own model service and API key/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Next", exact: true })).toHaveCount(0);
  await page.getByText("Show history folders", { exact: true }).click();
  await expect(review.getByText("/fixture/.codex/sessions", { exact: true })).toBeVisible();
  expect(await fitsViewport(page)).toBe(true);
  expect(posts).toEqual([]);
  await page.getByRole("button", { name: "Set up and index" }).click();
  await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
  await expect(page.getByRole("status")).toContainText("Indexing your history");
  expect(posts).toEqual([
    {
      revision: "",
      agents: { "claude-code": true, codex: true },
      since_days: 90,
      connect: [],
      index: true,
    },
  ]);
  update({ index: { state: "finished", ok: true, uploaded_sources: 2, unchanged_sources: 8 } });
  await expect(page.getByRole("status")).toContainText(
    "Uploaded 2 history sources. 8 sources were already current.",
  );
  await expect(page.getByRole("link", { name: "Open your chats" })).toBeVisible();
});

test("local setup comes first and can connect to a server after approval", async ({ page }) => {
  test.slow();
  const { posts, update } = await mockSetup(page, { ...detected, server: null, connected: false });
  const address = "https://mash.example.net";
  const requestId = "fixture-request";
  let connected = false;
  let requests = 0;
  let checks = 0;
  await page.route(/\/api\/server(?:\?.*)?$/, (route) =>
    route.fulfill({
      json: connected
        ? { may_change: true, server: address, node_id: "sherwood", group_id: "home" }
        : { may_change: true },
    }),
  );
  await page.route("**/api/server/connection/request", async (route) => {
    requests++;
    expect(route.request().postDataJSON()).toEqual({ address, node_id: "sherwood" });
    await route.fulfill({
      json: {
        request_id: requestId,
        pending: { code: "111111111111", node_id: "sherwood", expires_at: 4_000_000_000 },
      },
    });
  });
  await page.route("**/api/server/connection/status", async (route) => {
    checks++;
    expect(route.request().postDataJSON()).toEqual({ request_id: requestId });
    if (checks === 1) return route.fulfill({ json: "pending" });
    connected = true;
    update({
      configured: true,
      revision: "connected",
      connected: true,
      server: { ...readyServer, url: address, node: "sherwood" },
    });
    await route.fulfill({ json: "connected" });
  });

  await page.goto("/#/setup");
  await expect(page.getByText("Start the Ragabond service first.")).toBeVisible();
  await expect(page.getByText("Connect to an existing server", { exact: true })).toBeVisible();
  await expect(page.getByLabel("Ragabond server address")).not.toBeVisible();
  expect(requests).toBe(0);
  await page.getByText("Connect to an existing server", { exact: true }).click();
  await page.getByLabel("Ragabond server address").fill(address);
  await page.getByLabel("This machine’s name").fill("sherwood");
  await page.getByRole("button", { name: "Request connection" }).click();
  await expect(page.getByText("111111111111")).toBeVisible();
  await expect.poll(() => checks, { timeout: 12_000 }).toBe(2);
  await expect(page.getByText("Your Ragabond server is ready.")).toBeVisible({ timeout: 12_000 });
  expect(requests).toBe(1);
  expect(checks).toBe(2);
  expect(posts).toEqual([]);
});

test("the first review lets the reader connect just the agents they choose", async ({ page }) => {
  const { posts, update } = await mockSetup(page, {
    ...detected,
    integrations: detected.integrations.map((entry) => ({ ...entry, installed: true })),
  });
  await page.goto("/");
  const review = page.getByRole("region", { name: "Set up Ragabond" });
  await expect(review.getByText("no agents", { exact: true })).toBeVisible();
  await page.getByText("Choose agents to connect", { exact: true }).click();
  await expect(page.getByText(/plugin can also add chat excerpts automatically/)).toContainText(
    "The agent may send what it receives to its model provider.",
  );
  const claude = page.getByRole("switch", { name: "Connect Claude Code" });
  const codex = page.getByRole("switch", { name: "Connect Codex" });
  await expect(claude).not.toBeChecked();
  await expect(codex).not.toBeChecked();
  await codex.click();
  await expect(review.getByText("Codex", { exact: true })).toBeVisible();
  await expect(claude).not.toBeChecked();
  expect(posts).toEqual([]);
  await page.getByRole("button", { name: "Set up and index" }).click();
  await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
  expect(posts).toEqual([
    {
      revision: "",
      agents: { "claude-code": true, codex: true },
      since_days: 90,
      connect: ["codex"],
      index: true,
    },
  ]);
  update({ index: { state: "finished", ok: true, uploaded_sources: 2, unchanged_sources: 8 } });
});

test("a configured dashboard can connect another agent without indexing history", async ({
  page,
}) => {
  const { posts } = await mockSetup(
    page,
    {
      ...detected,
      configured: true,
      revision: "current",
      since_days: 7,
      histories: {
        ...detected.histories,
        codex: { roots: ["/fixture/.codex/sessions"], indexed: false },
      },
      integrations: [
        { agent: "claude-code", installed: true, connected: true },
        { agent: "codex", installed: true, connected: false },
      ],
      index: { state: "finished", ok: true, uploaded_sources: 10, unchanged_sources: 20 },
    },
    [
      {
        agent: "codex",
        mcp: { state: "done", command: "codex mcp add mash" },
        plugin: { state: "done", command: "codex plugin add mash@mash" },
        files: ["/fixture/.codex/config.toml"],
        undo: ["codex mcp remove mash"],
      },
    ],
  );
  await page.goto("/#/setup");
  await expect(page.getByText("the last 7 days", { exact: true })).toBeVisible();
  await page.getByText("Choose agents to connect", { exact: true }).click();
  await expect(page.getByText(/leaves any existing connection in place/)).toBeVisible();
  await expect(page.getByRole("link", { name: "Remove an agent connection" })).toHaveAttribute(
    "href",
    "https://ragabond.ai/agents/#disconnect-an-agent",
  );
  await expect(page.getByRole("switch", { name: "Connect Claude Code" })).toBeChecked();
  const codex = page.getByRole("switch", { name: "Connect Codex" });
  await expect(codex).not.toBeChecked();
  await codex.click();
  expect(posts).toEqual([]);
  await page.getByRole("button", { name: "Set up without indexing" }).click();
  await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
  await expect(page.getByRole("region", { name: "First index" })).toHaveCount(0);
  await expect(page.getByRole("link", { name: "Open your chats" })).toHaveAttribute(
    "href",
    "#/search",
  );
  await expect(page.getByRole("link", { name: "ask it to find a past chat" })).toHaveAttribute(
    "href",
    "https://ragabond.ai/agents/#try-it",
  );
  expect(posts).toEqual([
    {
      revision: "current",
      agents: { "claude-code": true, codex: false },
      since_days: 7,
      connect: ["claude-code", "codex"],
      index: false,
    },
  ]);
});

test("custom setup keeps the chosen paths, range and connections when checking the server again", async ({
  page,
}) => {
  const { posts, update } = await mockSetup(page, {
    ...detected,
    server: {
      ...readyServer,
      state: "unavailable",
      message: "The Mash server is unavailable.",
    },
  });
  await page.goto("/#/setup");
  await expect(page.getByRole("button", { name: "Set up and index" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Set up without indexing" })).toBeEnabled();
  await page.getByRole("button", { name: "Customize setup" }).click();
  await expect(
    page.getByRole("heading", { name: "Which histories should Ragabond index?" }),
  ).toBeFocused();
  await page.getByRole("switch", { name: "Index Codex" }).click();
  await page.getByRole("button", { name: "Next", exact: true }).click();
  await page.getByRole("radio", { name: "another number of days" }).click();
  await page.getByRole("spinbutton", { name: "Days of history" }).fill("7");
  await expect(page.getByText(rangeNotice)).toBeVisible();
  await page.getByRole("button", { name: "Next", exact: true }).click();
  await expect(page.getByText(/plugin can also add chat excerpts automatically/)).toBeVisible();
  await expect(page.getByRole("switch", { name: "Connect Claude Code" })).not.toBeChecked();
  await expect(page.getByRole("switch", { name: "Connect Codex" })).toBeDisabled();
  await page.getByRole("button", { name: "Review setup" }).click();
  await page.getByText("Show history folders", { exact: true }).click();
  await expect(page.getByText("/fixture/.claude/projects", { exact: true })).toBeVisible();
  await expect(page.getByText("/fixture/.codex/sessions", { exact: true })).toHaveCount(0);
  await expect(page.getByText("the last 7 days", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Set up Ragabond" }).getByText(rangeNotice),
  ).toBeVisible();
  await expect(page.getByText("no agents", { exact: true })).toBeVisible();
  await expect(page.getByText("The Mash server is unavailable.", { exact: true })).toBeVisible();
  expect(posts).toEqual([]);

  update({ server: readyServer });
  await page.getByRole("button", { name: "Check again" }).click();
  await expect(page.getByText("Your Ragabond server is ready.")).toBeVisible();
  await page.getByRole("button", { name: "Set up and index" }).click();
  await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
  expect(posts).toEqual([
    {
      revision: "",
      agents: { "claude-code": true, codex: false },
      since_days: 7,
      connect: [],
      index: true,
    },
  ]);
});

test("a computer with no service is told how to start one, then finds it", async ({ page }) => {
  const { update } = await mockSetup(page, { ...detected, server: null, connected: false });
  await page.goto("/#/setup");
  await expect(page.getByText("Start the Ragabond service first.")).toBeVisible();
  await expect(page.getByText("mash services start", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Set up and index" })).toHaveCount(0);
  // Started in a terminal: setup now reports the service on this computer.
  update({ server: readyServer });
  await page.getByRole("button", { name: "Check again" }).click();
  await expect(page.getByText("Your Ragabond server is ready.")).toBeVisible();
  await expect(page.getByText("Start the Ragabond service first.")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Set up and index" })).toBeEnabled();
});

test("a configuration from before the service opens on setup instead of failing pages", async ({
  page,
}) => {
  await mockSetup(page, { ...detected, configured: true, server: null, connected: false });
  await page.goto("/");
  await expect(page).toHaveURL(/#\/setup$/);
  await expect(page.getByText("Start the Ragabond service first.")).toBeVisible();
});

test("setup rechecks a refused server connection after saving", async ({ page }) => {
  const reason = "The server refused this machine’s token. Check its connection settings.";
  const { posts, update } = await mockSetup(page, {
    ...detected,
    server: { ...readyServer, state: "unavailable", message: reason },
  });
  await page.goto("/#/setup");
  await expect(page.getByText(reason, { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Set up and index" })).toHaveCount(0);
  await page.getByRole("button", { name: "Set up without indexing" }).click();
  await expect(page.getByRole("heading", { name: "Setup is saved" })).toBeVisible();
  await expect(page.getByText(reason, { exact: true })).toBeVisible();
  await expect(page.getByText("mash index", { exact: true })).toHaveCount(0);
  update({ server: readyServer });
  await page.getByRole("button", { name: "Check again" }).click();
  await expect(page.getByText("mash index", { exact: true })).toBeVisible();
  expect(posts).toHaveLength(1);
  expect(posts[0]).toMatchObject({ index: false });
});
