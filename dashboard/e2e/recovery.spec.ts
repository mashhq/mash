import { expect, type Page, test } from "@playwright/test";
import { documentLoads, fitsViewport, followRail, rail } from "./shell";

async function mockServices(page: Page): Promise<void> {
  await page.route("**/api/services/access", (route) =>
    route.fulfill({ json: { authentication_required: false, local_node: "local" } }),
  );
  await page.route("**/api/services", (route) => route.fulfill({ json: { machines: [] } }));
  await page.route("**/api/services/operations**", (route) => route.fulfill({ json: [] }));
}
const emptyCatalogue = { local_node: "local", truncated: false, chats: [] };
const chatsAlert = (page: Page) =>
  page.getByRole("alert").filter({ hasText: "Couldn’t load chats" });

test("opening chats while offline settles and retries without a document reload", async ({
  page,
  context,
}) => {
  const documents = documentLoads(page);
  await mockServices(page);
  let online = true;
  await page.route("**/api/chats**", (route) =>
    online ? route.fulfill({ status: 503, body: "starting" }) : route.abort("internetdisconnected"),
  );
  await page.route("**/api/records?**", (route) =>
    online
      ? route.fulfill({ json: { records: [], next_offset: null } })
      : route.abort("internetdisconnected"),
  );
  await page.goto("/#/services");
  await expect(page.getByRole("heading", { name: "Services", exact: true })).toBeVisible();
  online = false;
  await context.setOffline(true);
  await followRail(page, "Overview");
  await expect(chatsAlert(page)).toContainText("Could not reach Ragabond");
  await expect(page.getByRole("status", { name: "Loading" })).toHaveCount(0);
  await expect(page.getByText("Loading chats…", { exact: true })).toHaveCount(0);
  await context.setOffline(false);
  online = true;
  await page.route("**/api/chats**", (route) => route.fulfill({ json: emptyCatalogue }));
  await chatsAlert(page).getByRole("button", { name: "Retry", exact: true }).click();
  await expect(chatsAlert(page)).toHaveCount(0);
  await expect(page.getByText("No indexed chats yet.", { exact: false })).toBeVisible();
  await expect(page.getByRole("link", { name: "Update your chat history" })).toHaveAttribute(
    "href",
    "https://ragabond.ai/synchronization/#refresh-now",
  );
  expect(documents()).toBe(1);
});

for (const width of [390, 1440]) {
  test(`dropped chat connection has clear recovery without losing the shell at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 900 });
    const documents = documentLoads(page);
    await mockServices(page);
    await page.route("**/api/records?**", (route) =>
      route.fulfill({ json: { records: [], next_offset: null } }),
    );
    await page.route("**/api/chats**", (route) => route.abort("connectionfailed"));
    await page.goto("/");
    const alert = page.getByRole("alert");
    await expect(alert).toContainText("Couldn’t load chats");
    await expect(alert).toContainText("Could not reach Ragabond");
    // The Home context and its groups stay usable while chat history is unreachable.
    await expect(page.getByRole("heading", { name: "Home", exact: true })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Needs you", exact: true })).toBeVisible();
    if (width < 800)
      // The rail is always shown now, even on a phone: no drawer to open.
      await expect(rail(page)).toBeVisible();
    else await expect(rail(page).getByRole("link", { name: "Memory", exact: true })).toBeVisible();
    expect(await fitsViewport(page)).toBe(true);
    await page.screenshot({
      path: test.info().outputPath(`recovery-${width}.png`),
      fullPage: true,
    });
    let release: () => void = () => {};
    const ready = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route("**/api/chats**", async (route) => {
      await ready;
      await route.fulfill({ json: emptyCatalogue });
    });
    await alert.getByRole("button", { name: "Retry", exact: true }).click();
    // The retry is in flight: nothing claims an empty history yet.
    await expect(page.getByRole("button", { name: "Retry", exact: true })).toHaveCount(0);
    await expect(page.getByText("No indexed chats yet.", { exact: false })).toHaveCount(0);
    release();
    await expect(alert).toHaveCount(0);
    await expect(page.getByText("No indexed chats yet.", { exact: false })).toBeVisible();
    expect(documents()).toBe(1);
  });
}

// The earlier home page kept the error in place while a retry was in flight,
// with its button disabled and reading "Trying again…". Overview.svelte (and
// the other pages that pass busy={query.isFetching} to LoadError) render the
// error only while the query has one, and TanStack clears a first-load error
// the moment a refetch starts. The alert is therefore swapped for loading
// placeholders, LoadError's busy state is never shown, and a repeated failure
// announces a new alert each time.
test("a retry in flight keeps the error in place with a disabled button", async ({ page }) => {
  await mockServices(page);
  await page.route("**/api/records?**", (route) =>
    route.fulfill({ json: { records: [], next_offset: null } }),
  );
  await page.route("**/api/chats**", (route) => route.abort("connectionfailed"));
  await page.goto("/");
  const alert = chatsAlert(page);
  await expect(alert).toContainText("Could not reach Ragabond");
  let release: () => void = () => {};
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/api/chats**", async (route) => {
    await ready;
    await route.fulfill({ json: emptyCatalogue });
  });
  await alert.getByRole("button", { name: "Retry", exact: true }).click();
  await expect(alert.getByRole("button", { name: "Trying again…" })).toBeDisabled();
  release();
  await expect(alert).toHaveCount(0);
});

// A network change on the host (Wi-Fi, a VPN, Docker starting a container)
// makes Chromium abort requests in flight with ERR_NETWORK_CHANGED, even to
// 127.0.0.1. When one of the dashboard's own modules is lost that way, the
// page reloads instead of staying blank, a few times at most.
async function loseModule(page: Page, times: number): Promise<() => number> {
  let lost = 0;
  await page.route(
    (url) => url.pathname === "/src/lib/api.ts",
    (route) => {
      if (lost >= times) return route.fallback();
      lost++;
      return route.abort("connectionreset");
    },
  );
  return () => lost;
}

test("modules lost while the page loads are fetched again by reloading", async ({ page }) => {
  let documents = 0;
  page.on("request", (request) => {
    if (request.resourceType() === "document") documents++;
  });
  const navigations = documentLoads(page);
  await mockServices(page);
  // Two losses in a row, as a container's interface and its IPv6 address
  // coming up a second and a half apart can cause.
  const lost = await loseModule(page, 2);
  await page.goto("/#/services");
  await expect(page.getByRole("heading", { name: "Services", exact: true })).toBeVisible();
  expect(lost()).toBe(2);
  expect(documents).toBe(3);
  // The other tests' document counts leave the recovery reloads out.
  expect(navigations()).toBe(1);
  // The app ran, so a later lost module starts a fresh count.
  expect(
    await page.evaluate(() => sessionStorage.getItem("mash.reloads-after-load-failure")),
  ).toBeNull();
});

test("a module still missing after the reloads says so instead of a blank page", async ({
  page,
}) => {
  let documents = 0;
  page.on("request", (request) => {
    if (request.resourceType() === "document") documents++;
  });
  await mockServices(page);
  const lost = await loseModule(page, Number.POSITIVE_INFINITY);
  await page.goto("/#/services");
  const alert = page.getByRole("alert");
  await expect(alert).toContainText("Mash couldn’t load");
  await expect(alert).toContainText("the network changed while the page loaded");
  // The first load and three reloads, then no more.
  expect(documents).toBe(4);
  expect(lost()).toBe(4);
  await alert.getByRole("button", { name: "Reload" }).click();
  await expect.poll(() => documents).toBe(5);
  await expect(page.getByRole("alert")).toContainText("Mash couldn’t load");
  expect(documents).toBe(5);
});
