import { expect, type Page, test } from "@playwright/test";
import { fitsViewport, mockShell } from "./shell";

// The Mash server panel: what any joined machine reads with its own token,
// managing machines with the admin key saved here, and connecting by approval.
const NOW = 1_800_000_000;
const CODE = "123456789012";

const machines: Record<string, unknown>[] = [
  { group_id: "harbor", node_id: "build-box", state: "configured", delete_waiting: false },
  {
    group_id: "harbor",
    node_id: "laptop",
    state: "joined",
    fingerprint: "9f3a",
    credential_created_at: NOW - 86_400,
    published: {
      instance: "i",
      chats: 172,
      messages: 3410,
      last_synced_at: "2026-11-23T10:31:00Z",
    },
    delete_waiting: false,
  },
  {
    group_id: "harbor",
    node_id: "studio",
    state: "waiting",
    expires_at: NOW + 7_200,
    delete_waiting: false,
  },
];

async function mockServer(
  page: Page,
  adminKey: boolean,
  calls: unknown[] = [],
  pendingMachine?: string,
): Promise<void> {
  await mockShell(page);
  await page.route("**/api/server**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    const body = route.request().postDataJSON() as Record<string, unknown> | null;
    if (body) calls.push({ path, ...body });
    if (path === "/api/server")
      return route.fulfill({
        json: {
          server: "https://ragabond.harbor.example",
          group_id: "harbor",
          node_id: "laptop",
          admin_key: adminKey,
          may_change: true,
          status: {
            build: "4c1e09ab77d2",
            started_at: NOW - 600,
            now: NOW,
            group_id: "harbor",
            restart_needed: false,
            machines,
          },
        },
      });
    if (path === "/api/server/admin")
      return route.fulfill({
        json: {
          build: "4c1e09ab77d2",
          started_at: NOW - 600,
          now: NOW,
          machines,
          actions: [
            { at: NOW - 60, key: "ops", from: "laptop", action: "add", target: "harbor/studio" },
          ],
          keys: [{ name: "ops", created_at: NOW - 3_600 }],
        },
      });
    if (path === "/api/server/admin/connections")
      return route.fulfill({
        json: pendingMachine
          ? [{ code: CODE, node_id: pendingMachine, expires_at: NOW + 600 }]
          : [],
      });
    if (path === "/api/server/admin/connections/approve") {
      pendingMachine = undefined;
      return route.fulfill({ json: {} });
    }
    if (path === "/api/server/admin/change") return route.fulfill({ json: {} });
    if (path === "/api/server/admin/key") return route.fulfill({ json: { admin_key: true } });
    return route.fulfill({ status: 404, json: { error: { kind: "usage", message: "unknown" } } });
  });
}

async function shoot(page: Page, name: string): Promise<void> {
  expect(await fitsViewport(page)).toBe(true);
  const directory = process.env.MASH_SCREENSHOTS;
  if (directory) {
    const width = page.viewportSize()?.width ?? 0;
    await page.screenshot({ path: `${directory}/${name}-${width}.png`, fullPage: true });
  }
}

for (const width of [1440, 390]) {
  test.describe(`at ${width}px`, () => {
    test.use({ viewport: { width, height: width > 500 ? 1000 : 844 } });

    test("any joined machine sees the server's machines, without an admin key", async ({
      page,
    }) => {
      await mockServer(page, false);
      await page.goto("/#/machines");
      const panel = page.getByRole("region", { name: "Ragabond server" });
      await expect(panel).toContainText("https://ragabond.harbor.example");
      const list = panel.getByRole("list", { name: "Machines in harbor" });
      await expect(list.getByRole("listitem")).toHaveCount(3);
      await expect(list).toContainText("waiting to connect · expires in 120 min");
      await expect(list).toContainText("172 chats");
      await expect(panel.getByRole("button", { name: "Manage this server" })).toBeVisible();
      await shoot(page, "machines-readonly");
    });

    test("an admin approves a new machine with a matching code", async ({ page }) => {
      const calls: unknown[] = [];
      await mockServer(page, true, calls, "desk");
      await page.goto("/#/machines");
      const requests = page.getByRole("region", { name: "Connection requests" });
      const request = requests.getByRole("listitem").filter({ hasText: "desk" });
      await expect(request).toContainText(CODE);
      await expect(page.getByRole("list", { name: "Recent admin actions" })).toContainText(
        "add harbor/studio · key ops from laptop",
      );
      await shoot(page, "machines-admin");
      await request.getByRole("button", { name: "Approve", exact: true }).click();
      await expect(requests).toContainText("No requests yet.");
      expect(calls).toContainEqual({
        path: "/api/server/admin/connections/approve",
        code: CODE,
        group_id: "harbor",
        replace: false,
      });
    });

    test("duplicate machine names require replacing the credential explicitly", async ({
      page,
    }) => {
      const calls: unknown[] = [];
      await mockServer(page, true, calls, "laptop");
      await page.goto("/#/machines");
      const requests = page.getByRole("region", { name: "Connection requests" });
      await expect(requests.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
      await requests.getByRole("button", { name: "Approve and replace credential" }).click();
      await expect(requests).toContainText("No requests yet.");
      expect(calls).toContainEqual({
        path: "/api/server/admin/connections/approve",
        code: CODE,
        group_id: "harbor",
        replace: true,
      });
    });

    test("deleting what a removed machine published needs its name typed", async ({ page }) => {
      const removed = { ...machines[1], state: "removed", delete_requested: false };
      machines.splice(1, 1, removed);
      const calls: unknown[] = [];
      await mockServer(page, true, calls);
      await page.goto("/#/machines");
      await page.getByRole("button", { name: "Delete its history" }).first().click();
      const confirm = page.getByRole("form", { name: "Delete history from laptop" });
      const submit = confirm.getByRole("button", { name: "Delete history from laptop" });
      await expect(submit).toBeDisabled();
      await confirm.getByLabel("Type laptop to confirm").fill("Laptop");
      await expect(submit).toBeDisabled();
      await confirm.getByLabel("Type laptop to confirm").fill("laptop");
      await submit.click();
      expect(calls).toContainEqual({
        path: "/api/server/admin/change",
        change: "delete",
        group_id: "harbor",
        node_id: "laptop",
        confirm: "laptop",
      });
      machines.splice(1, 1, { ...removed, state: "joined" });
    });

    test("a machine stays disconnected until the server approves its request", async ({ page }) => {
      await mockShell(page);
      const requestId = "fixture-request";
      const address = "https://ragabond.harbor.example";
      let approved = false;
      let connected = false;
      await page.route("**/api/server**", async (route) => {
        const path = new URL(route.request().url()).pathname;
        if (path === "/api/server") {
          return route.fulfill({
            json: {
              admin_key: false,
              may_change: true,
              ...(connected ? { server: address, group_id: "harbor", node_id: "studio" } : {}),
            },
          });
        }
        if (path === "/api/server/connection/request") {
          expect(route.request().postDataJSON()).toEqual({ address, node_id: "studio" });
          return route.fulfill({
            json: {
              request_id: requestId,
              pending: { code: CODE, node_id: "studio", expires_at: NOW + 600 },
            },
          });
        }
        expect(path).toBe("/api/server/connection/status");
        expect(route.request().postDataJSON()).toEqual({ request_id: requestId });
        connected = approved;
        return route.fulfill({ json: connected ? "connected" : "pending" });
      });
      await page.goto("/#/machines");
      const connection = page.getByRole("region", { name: "Connect to a Ragabond server" });
      await connection.getByLabel("Ragabond server address").fill(address);
      await connection.getByLabel("This machine’s name").fill("studio");
      await connection.getByRole("button", { name: "Request connection" }).click();
      await expect(connection).toContainText("Waiting for approval");
      await expect(connection).toContainText(CODE);
      await expect(page.getByRole("region", { name: "Ragabond server", exact: true })).toHaveCount(
        0,
      );
      await shoot(page, "connection-pending");
      approved = true;
      await expect(
        page.getByRole("region", { name: "Ragabond server", exact: true }),
      ).toContainText(address, { timeout: 12_000 });
    });
  });
}
