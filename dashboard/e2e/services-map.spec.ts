import { expect, type Page, test } from "@playwright/test";
import { fitsViewport } from "./shell";

// The Services page draws every machine's services as a map: the chosen
// machine's pipeline in full, the Mash server it publishes to, and the
// other machines as cards. These fixtures cover a healthy group, a stopped
// search service with a machine that does not answer, and a phone.

const base = {
  checked_at: 1794140000,
  pid: null,
  diagnostics: [],
  logs_available: false,
  compatibility: null,
  control_revision: "fixture",
  control_note: "Managed in this dashboard's services configuration.",
  actions: [],
};
function service(id: string, name: string, kind: string, state = "healthy", extra = {}) {
  const summary = state === "healthy" ? "Running · ready" : state === "stopped" ? "Stopped" : state;
  return { ...base, id, name, kind, state, summary, ...extra };
}
function laptop(searchStopped: boolean) {
  return {
    id: "laptop",
    platform: "macos",
    checked_at: 1794140000,
    reachable: true,
    warnings: [],
    services: [
      service("watcher-leadership", "Index watcher", "watcher", "healthy", {
        summary: "Running · watching this index",
      }),
      service("managed-qdrant", "Qdrant", "qdrant", "healthy"),
      service("runtime-41", "Mash MCP · PID 41", "mcp", "healthy", { pid: 41 }),
      service("runtime-42", "Mash MCP · PID 42", "mcp", "healthy", { pid: 42 }),
      service("server", "Mash server", "server", searchStopped ? "stopped" : "healthy", {
        actions: searchStopped ? ["start"] : [],
        summary: searchStopped ? "Stopped" : "Connected",
      }),
    ],
  };
}
const NOW = 1794140000;
const iso = (secondsAgo: number) => new Date((NOW - secondsAgo) * 1000).toISOString();
const publishedAgo = (node: string, secondsAgo: number, documents = "ready") => ({
  group_id: "harbor",
  node_id: node,
  state: "joined",
  delete_waiting: false,
  published: { chats: 40, messages: 900, instance: "i", last_synced_at: iso(secondsAgo) },
  search: { metadata: "ready", lexical: "ready", dense: documents },
});
/** The Mash server's own report of laptop's group. `studio` joined but
 * never published, and this dashboard has no services entry for it. */
const serverView = {
  admin_key: false,
  may_change: false,
  server: "https://ragabond.harbor.example",
  group_id: "harbor",
  node_id: "laptop",
  status: {
    build: "fedcba9876543210",
    group_id: "harbor",
    now: NOW,
    restart_needed: false,
    started_at: NOW - 86_400,
    machines: [
      publishedAgo("laptop", 12 * 60),
      publishedAgo("workstation", 28 * 60),
      publishedAgo("build-box", 5 * 86_400, "stale"),
      { group_id: "harbor", node_id: "studio", state: "joined", delete_waiting: false },
    ],
  },
};

function status(uploadError: string | null) {
  return {
    ready: true,
    server: {
      url: "https://ragabond.harbor.example",
      node: "laptop",
      group: "harbor",
      state: "ready",
      message: null,
    },
    history: { group_id: "harbor", nodes: [] },
    uploads: { pending_commands: 0, pending_sources: 0, acknowledged: 12, history_revision: 12 },
    upload_error: uploadError,
    configuration: {
      path: "/fixture/config.toml",
      loaded: true,
      providers: { codex: { roots: ["/fixture/codex"] } },
      index: { since_days: null },
      records: { enabled: true },
      redaction: { output: true, publication: true },
    },
  };
}

async function mock(
  page: Page,
  problem: boolean,
  report = false,
  uploadError: string | null = null,
): Promise<{ actions: () => number; foreignReads: () => number }> {
  let actions = 0;
  let foreignReads = 0;
  await page.route("**/api/**", (route) => {
    const url = new URL(route.request().url());
    if (
      url.pathname.startsWith("/api/services/") &&
      url.searchParams.has("machine") &&
      url.searchParams.get("machine") !== "laptop"
    ) {
      foreignReads++;
      return route.fulfill({ status: 404 });
    }
    if (url.pathname === "/api/status") return route.fulfill({ json: status(uploadError) });
    if (url.pathname === "/api/server")
      return route.fulfill({ json: report ? serverView : { admin_key: false, may_change: false } });
    if (url.pathname === "/api/services/access")
      return route.fulfill({ json: { authentication_required: false, local_node: "laptop" } });
    if (url.pathname === "/api/services")
      return route.fulfill({
        json: {
          machines: [laptop(problem)],
        },
      });
    if (url.pathname === "/api/services/operations") return route.fulfill({ json: [] });
    if (url.pathname === "/api/services/installation")
      return route.fulfill({ json: { build: "0123456789abcdef", agents: [] } });
    if (url.pathname === "/api/services/action") {
      actions++;
      return route.fulfill({ status: 500, json: { error: { message: "not in this test" } } });
    }
    return route.fulfill({ json: { local_node: "laptop", chats: [], truncated: false } });
  });
  return { actions: () => actions, foreignReads: () => foreignReads };
}

async function shoot(page: Page, name: string): Promise<void> {
  const width = page.viewportSize()?.width ?? 0;
  expect(await fitsViewport(page)).toBe(true);
  const directory = process.env.MASH_SCREENSHOTS;
  if (!directory) return;
  await page.evaluate(() => scrollTo(0, 0));
  await page.screenshot({
    path: `${directory}/${test.info().project.name || "chromium"}-${name}-${width}.png`,
    fullPage: true,
  });
}

test.describe("at 1440px", () => {
  test.use({ viewport: { width: 1440, height: 1000 } });

  test("the map shows local services and how they connect", async ({ page }) => {
    await mock(page, false);
    await page.goto("/#/services");
    const map = page.getByRole("region", { name: "How your services connect" });
    await expect(map).toBeVisible();
    // A machine with no agents set up says so instead of showing an empty table.
    await expect(page.getByText("No agents are set up on laptop yet")).toBeVisible();
    for (const name of [
      "Agent histories",
      "Automatic indexing",
      "Search index",
      "Mash MCP",
      "Mash server",
    ])
      await expect(map.getByRole("link", { name: new RegExp(name) })).toBeVisible();
    await expect(map.getByRole("link", { name: /Mash MCP.*2 sessions/ })).toBeVisible();
    await expect(map.getByRole("link", { name: /workstation/ })).toHaveCount(0);
    // The connections are there in words too.
    await expect(map.getByRole("list", { name: "Connections" })).toContainText(
      "Automatic indexing uploads Mash server: working",
    );
    // There is no list view to switch to.
    await expect(
      page.getByRole("heading", { level: 2, name: "Services", exact: true }),
    ).toHaveCount(0);
    await map.getByRole("link", { name: /Search index/ }).click();
    await expect(page).toHaveURL(/place=search/);
    const panel = page.getByRole("complementary", { name: "Search index details" });
    await expect(panel).toContainText("built by your Ragabond server from its history database");
    await expect(panel.getByRole("link", { name: "Full details" })).toHaveAttribute(
      "href",
      "#/services?machine=laptop&service=managed-qdrant",
    );
    await expect(map.getByRole("link", { name: /Search index/ })).toHaveAttribute(
      "aria-current",
      "true",
    );
    await shoot(page, "healthy");
    await page.keyboard.press("Tab");
    await panel.getByRole("link", { name: "Close details" }).click();
    await expect(panel).toHaveCount(0);
  });

  test("a stopped service shows what it breaks and how to start it", async ({ page }) => {
    const fixture = await mock(page, true);
    await page.goto("/#/services?machine=laptop&place=server");
    const map = page.getByRole("region", { name: "How your services connect" });
    await expect(map.getByRole("link", { name: /Mash server.*Stopped/ })).toBeVisible();
    // The readers are not at fault, but they cannot search.
    await expect(map.getByRole("link", { name: /Mash MCP.*mash server is down/ })).toBeVisible();
    await expect(map.getByRole("list", { name: "Connections" })).toContainText(
      "Mash MCP queries Mash server: broken",
    );
    const panel = page.getByRole("complementary", { name: "Mash server details" });
    await expect(panel).toContainText("What this stops");
    await panel.getByRole("button", { name: "Start", exact: true }).click();
    const confirm = panel.getByRole("group", { name: "Confirm service action" });
    await expect(confirm).toContainText("Start Mash server on laptop?");
    // Asked from the panel, the question appears once.
    await expect(page.getByRole("group", { name: "Confirm service action" })).toHaveCount(1);
    await shoot(page, "problem");
    await confirm.getByRole("button", { name: "Cancel" }).click();
    expect(fixture.actions()).toBe(0);
  });
});

test.describe("with the Mash server's report", () => {
  for (const width of [1440, 390]) {
    test(`the server band shows the server, its machines and when each published at ${width}px`, async ({
      page,
    }) => {
      await page.setViewportSize({ width, height: width > 500 ? 1000 : 844 });
      await mock(page, false, true);
      await page.goto("/#/services");
      const map = page.getByRole("region", { name: "How your services connect" });
      await expect(
        map.getByText("https://ragabond.harbor.example").filter({ visible: true }).first(),
      ).toBeVisible();
      await expect(
        map.getByRole("link", { name: /Mash server.*harbor · 4 machines/ }),
      ).toBeVisible();
      // The server's search index is its own box, with the state the server
      // reports: behind on build-box, so its connection is not yet confirmed.
      await expect(
        map.getByRole("link", { name: /Search index.*Catching up with build-box/ }),
      ).toBeVisible();
      await expect(map.getByRole("list", { name: "Connections" })).toContainText(
        "Mash server builds Search index: not confirmed",
      );
      await expect(
        map.getByText("uploaded 28m ago").filter({ visible: true }).first(),
      ).toBeVisible();
      await expect(map.getByText("5 days old").filter({ visible: true }).first()).toBeVisible();
      for (const name of ["workstation", "build-box", "studio"])
        await expect(map.locator(`a[href*="machine=${name}"]`)).toHaveCount(0);
      // A machine only the server knows of has a card but no map to open.
      await expect(
        map.getByText("nothing uploaded yet").filter({ visible: true }).first(),
      ).toBeVisible();
      await expect(map.getByRole("link", { name: /studio/ })).toHaveCount(0);
      await expect(
        map
          .getByText(/uploads · 12m ago/)
          .filter({ visible: true })
          .first(),
      ).toBeVisible();
      await shoot(page, "shared-band");
      await map.getByRole("link", { name: /Mash server/ }).click();
      const panel = page.getByRole("complementary", { name: "Mash server details" });
      await expect(panel).toContainText("harbor");
      const machines = panel.getByRole("region", { name: "Machines uploading here" });
      await expect(machines).toContainText("workstation");
      await expect(machines).toContainText("uploaded 28m ago");
      await expect(machines).toContainText("5 days old");
      await expect(machines).toContainText("nothing uploaded yet");
      expect(await fitsViewport(page)).toBe(true);
    });
  }

  test("a queue inspection error belongs to its machine", async ({ page }) => {
    const refused =
      "The watcher's publications have been refused for 5 hours: set MASH_NODE_TOKEN to this node's API token";
    const fixture = await mock(page, false, true, refused);
    await page.goto("/#/services?machine=laptop&place=server");
    const panel = page.getByRole("complementary", { name: "Mash server details" });
    await expect(panel.getByRole("alert")).toContainText("set MASH_NODE_TOKEN");
    await page.goto("/#/services?machine=workstation&place=server");
    await expect(page.getByRole("alert")).toContainText("Open the dashboard on this computer");
    await expect(page.getByRole("complementary", { name: "Mash server details" })).toHaveCount(0);
    await expect(page.getByText("This computer is healthy", { exact: true })).toBeVisible();
    await expect(page.getByText(/Recent activity on workstation/)).toHaveCount(0);
    await page.getByRole("button", { name: "Check again", exact: true }).click();
    await expect(page.getByRole("button", { name: "Check again", exact: true })).toBeEnabled();
    expect(fixture.foreignReads()).toBe(0);
  });

  test("without a report the band says what is not reported", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 1000 });
    await mock(page, false);
    await page.goto("/#/services");
    const map = page.getByRole("region", { name: "How your services connect" });
    await expect(map.getByText("address not reported").filter({ visible: true })).toBeVisible();
    await expect(map.getByRole("link", { name: /Search index/ })).toBeVisible();
  });
});

test.describe("at 390px", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("on a phone the map reads top to bottom and stays tappable", async ({ page }) => {
    await mock(page, true);
    await page.goto("/#/services");
    const map = page.getByRole("region", { name: "How your services connect" });
    for (const name of ["Mash server", "Agent histories", "Automatic indexing", "Search index"])
      await expect(map.getByRole("link", { name: new RegExp(name) })).toBeVisible();
    await expect(map.getByText("queried by")).toBeVisible();
    await shoot(page, "phone");
    await map.getByRole("link", { name: /Search index/ }).click();
    await expect(page.getByRole("complementary", { name: "Search index details" })).toBeVisible();
    expect(await fitsViewport(page)).toBe(true);
  });
});
