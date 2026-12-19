import { expect } from "@playwright/test";
import { route, test } from "./routes";

const publisherFingerprint = "0123456789ab0123456789ab0123456789ab0123456789ab0123456789abcdef";

const chats = [
  { chat_id: "native", provider: "codex", title: "Native conversation" },
  { chat_id: "custom:reference:shared", provider: "custom", title: "Exported conversation" },
  { chat_id: "custom:other:shared", provider: "custom", title: "Other exporter conversation" },
].map((chat) => ({ ...chat, node_id: "local", updated_at: Date.now() }));

for (const phone of [false, true]) {
  test.describe(phone ? "phone exporters" : "desktop exporters", () => {
    test.use({ viewport: { width: phone ? 390 : 1280, height: 900 } });
    test("names each exporter, shows rejected files, and sends mixed agent choices", async ({
      page,
    }, testInfo) => {
      const searches: string[] = [];
      let repaired = false;
      let control = { enabled: true, generation: 0 };
      const actions: string[] = [];
      const activated = new Set<string>();
      await route(page, "**/api/**", (fixture) => {
        const url = new URL(fixture.request().url());
        if (url.pathname === "/api/chats")
          return fixture.fulfill({ json: { local_node: "local", truncated: false, chats } });
        if (url.pathname === "/api/status")
          return fixture.fulfill({
            json: {
              ready: true,
              server: null,
              history: null,
              uploads: null,
              watcher: { running: true },
              configuration: {
                path: "/fixture/config.toml",
                loaded: true,
                providers: {},
                index: {},
                records: { enabled: true },
                redaction: { output: true, publication: true },
              },
              connectors: [
                {
                  id: "codex",
                  control,
                  roots: ["/fixture/codex"],
                  package_error: null,
                  report_error: null,
                  report: {
                    checked_at: 1700000100,
                    last_read_at: 1700000000,
                    scan: repaired
                      ? { state: "complete" }
                      : { state: "failed", reason: "connector process exited" },
                  },
                },
                {
                  id: "reference",
                  roots: ["/fixture/reference"],
                  package_release: {
                    revision: activated.has("reference") ? 3 : 2,
                    publisher_fingerprint: publisherFingerprint,
                  },
                },
              ],
              exporters: [
                {
                  exporter: "reference",
                  checked_at: 1700000000,
                  files: 2,
                  rejected: repaired ? 0 : 1,
                  problems: repaired
                    ? []
                    : [
                        {
                          file: "broken.json",
                          reason: "inbox history is incomplete; the earlier chat is retained",
                        },
                      ],
                  omitted_problems: 0,
                },
              ],
            },
          });
        if (url.pathname === "/api/services/settings")
          return fixture.fulfill({
            json: {
              path: "/fixture/config.toml",
              revision: "settings",
              editable: true,
              agents: {},
              memory_capture: true,
              hide_credentials: { output: true, publication: true },
              home_time_zone: { time_zone: "UTC", source: "machine" },
            },
          });
        if (url.pathname === "/api/services/connectors") {
          const change = fixture.request().postDataJSON();
          expect(change.id).toBe("codex");
          expect(change.generation).toBe(control.generation);
          actions.push(change.action);
          control = { enabled: change.action !== "disable", generation: control.generation + 1 };
          return fixture.fulfill({ json: control });
        }
        if (url.pathname === "/api/services/connector-packages") {
          if (fixture.request().method() === "POST") {
            const install = fixture.request().postDataJSON();
            expect(install).toEqual({ id: install.id, review: `review-${install.id}` });
            expect(["new-reader", "reference"]).toContain(install.id);
            activated.add(install.id);
            return fixture.fulfill({
              json: {
                id: install.id,
                revision: install.id === "reference" ? 3 : 1,
                roots: [`/fixture/${install.id}`],
              },
            });
          }
          return fixture.fulfill({
            json: {
              editable: true,
              packages: ["new-reader", "reference"]
                .filter((id) => !activated.has(id))
                .map((id) => ({
                  id,
                  revision: id === "reference" ? 3 : 1,
                  installed_revision: id === "reference" ? 2 : null,
                  roots: [`/fixture/${id}`],
                  publisher_fingerprint: publisherFingerprint,
                  review: `review-${id}`,
                })),
              rejected: [],
            },
          });
        }
        if (url.pathname === "/api/search") {
          searches.push(url.searchParams.get("agent") ?? "");
          return fixture.fulfill({
            json: {
              results: chats.slice(0, 2).map((chat) => ({
                ...chat,
                matches: [{ message_id: "match", snippet: "Found dialogue" }],
              })),
              next_offset: null,
            },
          });
        }
        if (url.pathname === "/api/records")
          return fixture.fulfill({ json: { records: [], next_offset: null } });
        if (url.pathname === "/api/projects/choices")
          return fixture.fulfill({ json: { pinned: [], hidden: [], editable: false } });
        if (url.pathname === "/api/insights/time-zone")
          return fixture.fulfill({ json: { time_zone: "UTC" } });
        return fixture.fulfill({ status: 404 });
      });
      await page.goto("/#/agents");
      const connectors = page.getByRole("region", { name: "History connectors on this machine" });
      await expect(connectors.getByText("Signed revision 2", { exact: false })).toBeVisible();
      const packages = page.getByRole("region", { name: "Staged connector packages" });
      await expect(packages.getByText("/fixture/new-reader")).toBeVisible();
      await packages.getByRole("button", { name: "Install new-reader" }).click();
      await expect(packages.getByRole("status")).toHaveText("Installed new-reader revision 1.");
      await packages.getByRole("button", { name: "Update reference" }).click();
      await expect(connectors.getByText("Signed revision 3", { exact: false })).toBeVisible();
      await expect(connectors.getByText("/fixture/codex")).toBeVisible();
      await expect(connectors.getByText("connector process exited")).toBeVisible();
      await expect(
        connectors.getByText("Last successful source read", { exact: false }),
      ).toBeVisible();
      await expect(page.getByRole("link", { name: "reference", exact: true })).toBeVisible();
      await expect(page.getByRole("link", { name: "other", exact: true })).toBeVisible();
      await expect(page.getByText("2 files checked · 1 rejected")).toBeVisible();
      await expect(
        page.getByText("inbox history is incomplete; the earlier chat is retained", {
          exact: false,
        }),
      ).toBeVisible();
      await page.screenshot({
        path: testInfo.outputPath("exporters.png"),
        fullPage: true,
      });
      repaired = true;
      await page.getByRole("button", { name: "Check again" }).click();
      await expect(connectors.getByText("connector process exited")).toHaveCount(0);
      await expect(page.getByText("2 files checked · 0 rejected")).toBeVisible();
      const enabled = connectors.getByRole("switch", { name: "Enable codex" });
      await enabled.click();
      await expect(connectors.getByText("Disabled", { exact: true })).toBeVisible();
      await expect(connectors.getByRole("button", { name: "Restart codex" })).toBeDisabled();
      await enabled.click();
      await expect(enabled).toBeChecked();
      await connectors.getByRole("button", { name: "Restart codex" }).click();
      await expect.poll(() => actions).toEqual(["disable", "enable", "restart"]);
      await expect(
        page.getByText("inbox history is incomplete; the earlier chat is retained", {
          exact: false,
        }),
      ).toHaveCount(0);
      await page.goto("/#/search?q=Hello&agent=codex,custom%3Areference");
      await expect(page.getByText("Exported conversation", { exact: true }).first()).toBeVisible();
      await expect(page.getByText("Native conversation", { exact: true }).first()).toBeVisible();
      await expect(page.getByText("Other exporter conversation", { exact: true })).toHaveCount(0);
      expect(searches).toContain("codex,custom:reference");
    });
  });
}
