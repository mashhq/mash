import { expect, type Page, test } from "@playwright/test";
import { fitsViewport } from "./shell";

// Local plugin repair submits once and reads its receipt.

const present = (component: string) => ({
  component,
  state: "present",
  message: `${component} found`,
  remediation: null,
});
const oldBuild = "0123456789abcdef";
function installation(fixed: boolean, build: string) {
  const plugin = fixed
    ? present("plugin")
    : {
        component: "plugin",
        state: "outdated",
        message:
          "Installed Mash plugin 0.4.0 is older than 0.5.0, the version bundled with this CLI.",
        remediation: "Update the Mash plugin through your agent, then restart it.",
      };
  return {
    build,
    agents: [
      {
        agent: "claude-code",
        expected: true,
        connected: fixed,
        steps: [present("mcp"), plugin, present("skill"), present("hooks")],
      },
    ],
  };
}

interface Mock {
  reinstall: "succeeded" | "refused";
}
async function mock(page: Page, { reinstall }: Mock) {
  const seen = { reinstalls: [] as unknown[] };
  let fixed = false;
  let reinstalled = false;
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    switch (url.pathname) {
      case "/api/services/access":
        return route.fulfill({ json: { authentication_required: false, local_node: "macbook" } });
      case "/api/services":
        return route.fulfill({
          json: {
            machines: [
              {
                id: "macbook",
                platform: "darwin",
                checked_at: 1,
                reachable: true,
                warnings: [],
                services: [],
              },
            ],
          },
        });
      case "/api/services/installation":
        expect(url.searchParams.get("machine")).toBe("macbook");
        return route.fulfill({
          json: installation(fixed, oldBuild),
        });
      case "/api/services/action": {
        const body = request.postDataJSON();
        seen.reinstalls.push(body);
        if (reinstall === "refused")
          return route.fulfill({
            status: 502,
            json: { error: { message: "Action outcome could not be verified." } },
          });
        reinstalled = true;
        return route.fulfill({
          json: {
            request: body,
            requested_at: 2,
            completed_at: null,
            outcome: "pending",
            message: "Reinstalling the plugin, as `mash init --yes --no-index` does.",
          },
        });
      }
      case "/api/services/operations": {
        const body = seen.reinstalls.at(-1);
        if (reinstalled) fixed = true;
        return route.fulfill({
          json: body
            ? [
                {
                  request: body,
                  requested_at: 2,
                  completed_at: 3,
                  outcome: "succeeded",
                  message: "The plugin is current for Claude Code.",
                },
              ]
            : [],
        });
      }
    }
    return route.fulfill({ json: { local_node: "macbook", chats: [], truncated: false } });
  });
  return seen;
}

for (const width of [390, 1280]) {
  test(`one button reinstalls the local plugin, then leaves the restart at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    const seen = await mock(page, { reinstall: "succeeded" });
    await page.goto("/#/services?machine=macbook");
    const fix = page.getByRole("group", { name: "Fix the plugin on macbook" });
    await expect(fix).toBeVisible();
    await expect(page.getByText("does not match the Mash installed on macbook")).toBeVisible();
    // The manual steps stay as a fallback, folded away.
    await expect(page.getByText("Do it by hand")).toBeVisible();
    await expect(
      page.getByRole("button", { name: "Copy mash init --yes --no-index" }),
    ).toBeHidden();
    await page.screenshot({ path: `test-results/plugin-repair-${width}.png`, fullPage: true });
    await fix.getByRole("button", { name: "Reinstall the plugin" }).click();
    await expect(fix.getByText("Plugin reinstalled on macbook.")).toBeVisible({ timeout: 15_000 });
    await expect(fix.getByText("This one is yours:")).toBeVisible();
    expect(seen.reinstalls).toEqual([
      expect.objectContaining({
        machine: "macbook",
        service: "agent-plugins",
        action: "reinstall_plugin",
        control_revision: oldBuild,
      }),
    ]);
    await page.screenshot({ path: `test-results/plugin-repair-done-${width}.png`, fullPage: true });
    // A fresh check finds the plugin current; the restart reminder stays.
    await fix.getByRole("button", { name: "Check the plugin again" }).click();
    await expect(page.getByText("does not match the Mash installed on macbook")).toHaveCount(0);
    await expect(page.getByText("This one is yours:")).toBeVisible();
    expect(await fitsViewport(page)).toBe(true);
  });
}

test("a refused local reinstall opens the manual steps", async ({ page }) => {
  const seen = await mock(page, { reinstall: "refused" });
  await page.goto("/#/services?machine=macbook");
  const fix = page.getByRole("group", { name: "Fix the plugin on macbook" });
  await fix.getByRole("button", { name: "Reinstall the plugin" }).click();
  await expect(fix.getByRole("alert")).toContainText("Action outcome could not be verified.");
  expect(seen.reinstalls).toHaveLength(1);
  await expect(page.getByRole("button", { name: "Copy mash init --yes --no-index" })).toBeVisible();
});
