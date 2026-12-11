import { expect, test } from "@playwright/test";
import { documentLoads, fitsViewport } from "./shell";

for (const width of [390, 1440]) {
  test(`services open directly, inspect runtimes and manage explicit targets at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    const documents = documentLoads(page);
    let serviceReads = 0,
      mutations = 0,
      running = false;
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    const base = {
      control_revision: "fixture-target",
      checked_at: 1794140000,
      pid: null,
      diagnostics: [],
      logs_available: false,
      compatibility: null,
      control_note: "Managed explicitly in configuration.",
    };
    const machines = () => ({
      machines: [
        {
          id: "xenia",
          platform: "linux",
          checked_at: 1794140000,
          reachable: true,
          warnings: [],
          services: [
            {
              ...base,
              id: "managed-watch",
              name: "Index watcher",
              kind: "watcher",
              state: running ? "healthy" : "stopped",
              summary: running ? "Running" : "Stopped",
              actions: running ? ["stop", "restart"] : ["start"],
              logs_available: true,
            },
            {
              ...base,
              id: "runtime-10",
              name: "Mash MCP · PID 10",
              kind: "mcp",
              state: "failed",
              summary: "Running · older build",
              actions: [],
              control_note: "Reconnect Mash from the owning agent.",
              compatibility: {
                running_build: "old-build",
                observer_build: "new-build",
                state: "failed",
                blocked: "Reconnect to load the installed build.",
                next_step: "Reconnect the MCP.",
              },
            },
          ],
        },
        {
          id: "macbook",
          platform: "unknown",
          checked_at: 1794140000,
          reachable: false,
          warnings: ["Machine could not be reached"],
          services: [],
        },
      ],
    });
    await page.route("**/api/**", async (route) => {
      const request = route.request(),
        url = new URL(request.url());
      if (url.pathname === "/api/services/access")
        return route.fulfill({ json: { authentication_required: false, local_node: "xenia" } });
      if (url.pathname.startsWith("/api/services")) {
        expect(request.headers().authorization).toBeUndefined();
        if (url.pathname === "/api/services") {
          serviceReads++;
          return route.fulfill({ json: machines() });
        }
        if (url.pathname === "/api/services/log")
          return route.fulfill({
            json: {
              text: "<script>not executable</script>\nWatcher started",
              checked_at: 1794140000,
            },
          });
        if (url.pathname === "/api/services/operations") return route.fulfill({ json: [] });
        if (url.pathname === "/api/services/installation") {
          expect(url.searchParams.get("machine")).toBe("xenia");
          const present = (component: string) => ({
            component,
            state: "present",
            message: `${component} found`,
            remediation: null,
          });
          const installed = ["mcp", "plugin", "skill", "hooks"].map(present);
          return route.fulfill({
            json: {
              build: "0123456789abcdef",
              agents: [
                {
                  agent: "codex",
                  expected: true,
                  connected: false,
                  steps: [
                    ...installed,
                    {
                      component: "hook_trust",
                      state: "missing",
                      message: "No user-level Codex trust record found for this hook.",
                      remediation: "Open /hooks in Codex and trust the current Mash hooks.",
                    },
                  ],
                },
                { agent: "claude-code", expected: true, connected: true, steps: installed },
              ],
            },
          });
        }
        if (url.pathname === "/api/services/action") {
          mutations++;
          const body = request.postDataJSON();
          expect(body.machine).toBe("xenia");
          expect(body.service).toBe("managed-watch");
          expect(body.request_id).toMatch(/^[\da-f-]{36}$/);
          if (body.action === "restart")
            return route.fulfill({
              status: 502,
              json: { error: { message: "Outcome unknown. Check status before retrying." } },
            });
          expect(body.action).toBe("start");
          running = true;
          return route.fulfill({
            json: {
              request: body,
              requested_at: 1794140000,
              completed_at: 1794140001,
              outcome: "succeeded",
              message: "Requested process state observed.",
            },
          });
        }
      }
      return route.fulfill({ json: { local_node: "xenia", chats: [], truncated: false } });
    });
    await page.clock.install();
    await page.goto("/#/services");
    await expect(page.getByRole("heading", { name: "Services", exact: true })).toBeVisible();
    await expect(page.getByLabel("Services access token")).toHaveCount(0);
    // The map shows the local machine in full and the others as cards.
    const map = page.getByRole("region", { name: "How your services connect" });
    await expect(map.getByRole("link", { name: /macbook.*Did not answer/ })).toBeVisible();
    const attention = page.getByRole("region", { name: "Needs attention" });
    await expect(attention).toContainText("macbook could not be reached.");
    await expect(map.getByRole("link", { name: /Automatic indexing/ })).toBeVisible();
    // Each fault is listed with what to do about it and, where one exists, its control.
    await expect(attention).toContainText("Mash MCP · PID 10 on xenia: Running · older build.");
    await expect(attention.getByText("Reconnect the MCP.")).toBeVisible();
    await attention.getByRole("button", { name: "Start", exact: true }).click();
    const inline = attention.getByRole("group", { name: "Confirm service action" });
    await expect(inline).toContainText("Start Index watcher on xenia?");
    await inline.getByRole("button", { name: "Cancel", exact: true }).click();
    expect(mutations).toBe(0);
    // A deployed plugin whose hooks await approval is visible from the list.
    const setup = page
      .locator("section")
      .filter({ has: page.getByRole("heading", { name: "Agent setup", exact: true }) });
    await expect(
      setup.getByText("Codex has not approved the Mash hooks, so they do not run."),
    ).toBeVisible();
    await expect(setup.getByText("Ready", { exact: true })).toBeVisible();
    await expect(
      setup.getByText("Open /hooks in Codex, trust the Mash hooks, then start a new session."),
    ).toBeVisible();
    await map.getByRole("link", { name: /Mash MCP/ }).click();
    await page
      .getByRole("complementary", { name: "Mash MCP details" })
      .getByRole("link", { name: "Full details" })
      .click();
    await expect(page.getByRole("heading", { name: "Runtime compatibility" })).toBeVisible();
    await expect(page.getByText("Reconnect the MCP.", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Restart", exact: true })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Start", exact: true })).toHaveCount(0);
    await page.getByRole("link", { name: "Back to services" }).click();
    await expect(page).toHaveURL(/#\/services\?machine=xenia$/);
    await expect(setup.getByText("Codex has not approved the Mash hooks")).toBeVisible();
    // A machine's card opens its own map; its faults stay listed.
    await map.getByRole("link", { name: /macbook/ }).click();
    await expect(page).toHaveURL(/machine=macbook/);
    await expect(page.getByRole("region", { name: "Needs attention" })).toContainText(
      "macbook could not be reached.",
    );
    await expect(map.getByRole("link", { name: /Automatic indexing/ })).toHaveCount(0);
    await map.getByRole("link", { name: /xenia/ }).click();
    await map.getByRole("link", { name: /Automatic indexing/ }).click();
    await page
      .getByRole("complementary", { name: "Automatic indexing details" })
      .getByRole("link", { name: "Full details" })
      .click();
    await expect(page.getByText("Start it to bring it back.")).toBeVisible();
    await page.getByRole("button", { name: "Start", exact: true }).click();
    const confirm = page.getByRole("group", { name: "Confirm service action" });
    await expect(confirm).toContainText("Start Index watcher on xenia?");
    expect(mutations).toBe(0);
    await confirm.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(confirm).toHaveCount(0);
    expect(mutations).toBe(0);
    await page.getByRole("button", { name: "Start", exact: true }).click();
    await page.getByRole("button", { name: "Confirm start" }).click();
    await expect(page.getByRole("button", { name: "Restart", exact: true })).toBeVisible();
    expect(mutations).toBe(1);
    await page.getByRole("button", { name: "View log" }).click();
    await expect(page.locator(".service-log")).toContainText("<script>not executable</script>");
    await expect(page.locator(".service-log script")).toHaveCount(0);
    await page.getByRole("button", { name: "Hide log" }).click();
    await expect(page.locator(".service-log")).toHaveCount(0);
    await page.getByRole("button", { name: "Restart", exact: true }).click();
    await page.getByRole("button", { name: "Confirm restart" }).click();
    await expect(page.getByRole("alert")).toContainText("Outcome unknown");
    // An unconfirmed outcome blocks further actions until status is checked again.
    await expect(page.getByRole("button", { name: "Restart", exact: true })).toBeDisabled();
    await expect(page.getByRole("button", { name: "Stop", exact: true })).toBeDisabled();
    await page.waitForLoadState("networkidle");
    const reads = serviceReads;
    await page.clock.runFor(91_000);
    expect(serviceReads).toBe(reads);
    expect(mutations).toBe(2);
    expect(await fitsViewport(page)).toBe(true);
    expect(documents()).toBe(1);
    expect(errors).toEqual([]);
  });
}

for (const width of [390, 1440]) {
  test(`one machine's services read on a phone and name every part at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    const present = (component: string) => ({
      component,
      state: "present",
      message: `${component} found`,
      remediation: null,
    });
    await page.route("**/api/**", (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path === "/api/services/access")
        return route.fulfill({ json: { authentication_required: false, local_node: "xenia" } });
      if (path === "/api/services/settings")
        return route.fulfill({
          json: {
            path: "/fixture/config.toml",
            revision: "r1",
            editable: true,
            agents: {},
            since_days: null,
            server: null,
            memory_capture: false,
            hide_credentials: { output: true, publication: true },
            home_time_zone: { time_zone: "UTC", source: "machine" },
          },
        });
      if (path === "/api/services")
        return route.fulfill({
          json: {
            machines: [
              {
                id: "xenia",
                platform: "linux",
                checked_at: 1794140000,
                reachable: true,
                warnings: [],
                services: [
                  {
                    id: "qdrant",
                    name: "Qdrant",
                    kind: "qdrant",
                    state: "healthy",
                    summary: "Ready",
                    actions: [],
                    control_revision: "r",
                    checked_at: 1794140000,
                    pid: null,
                    diagnostics: [],
                    logs_available: false,
                    compatibility: null,
                    control_note: "Managed by the server operator.",
                  },
                ],
              },
            ],
          },
        });
      if (path === "/api/services/installation")
        return route.fulfill({
          json: {
            build: "0123456789abcdef",
            agents: [
              {
                agent: "claude-code",
                expected: true,
                connected: true,
                steps: ["mcp", "plugin", "skill"].map(present),
              },
            ],
          },
        });
      return route.fulfill({ json: [] });
    });
    await page.goto("/#/services?machine=xenia");
    const map = page.getByRole("region", { name: "How your services connect" });
    await expect(map.getByRole("link", { name: /Search index.*Ready/ })).toBeVisible();
    expect(await fitsViewport(page)).toBe(true);
    const setup = page
      .locator("section")
      .filter({ has: page.getByRole("heading", { name: "Agent setup", exact: true }) });
    // A ready agent is one line; its checks are behind Details, each said once.
    await expect(setup.getByText("Ready", { exact: true })).toBeVisible();
    await setup.getByText("Details", { exact: true }).click();
    for (const part of ["Connection", "Plugin", "Skill"])
      await expect(setup.getByText(part, { exact: true })).toHaveCount(1);
    await expect(setup.getByRole("link", { name: "Connect an agent" })).toHaveAttribute(
      "href",
      "#/setup",
    );
    // A service with nothing to control says so instead of an empty panel.
    await map.getByRole("link", { name: /Search index/ }).click();
    await page
      .getByRole("complementary", { name: "Search index details" })
      .getByRole("link", { name: "Full details" })
      .click();
    await expect(page.getByText("No actions are available for this service here.")).toBeVisible();
    await expect(page.getByRole("link", { name: "How to turn on service controls" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Diagnostics", exact: true })).toBeVisible();
  });
}
