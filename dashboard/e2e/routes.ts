import { test as base, type Page, type Request, type Route } from "@playwright/test";

// Fixture routes that a test can end safely.
//
// page.unrouteAll({ behavior: "wait" }) is not safe with two handlers in
// flight (Playwright 1.64): it empties the page's route list before waiting,
// so the first handler to return switches interception off, which sends the
// other request to the network and makes its route.fulfill fail with "Route
// is already handled!". Register fixture routes with `route` and end them
// with `endRouting` instead. Specs that use them import `test` from here, which
// lets the routes finish answering before the page closes at the end of a test.

type Handler = (route: Route, request: Request) => unknown;

interface Routing {
  readonly registered: { url: string; handler: Handler }[];
  /** Tracked handlers that have not returned. */
  readonly active: Set<Promise<unknown>>;
  /** Requests a tracked handler has taken that the browser has not finished. */
  readonly pending: Set<Request>;
  /** Requests the browser has finished or given up, which a handler may still hold. */
  readonly settled: WeakSet<Request>;
  readonly idle: (() => void)[];
}

const routings = new WeakMap<Page, Routing>();
/** Matches no request: kept installed so interception stays on while handlers finish. */
const keepAlive = "**/__mash-e2e-keep-routing__";

function routing(page: Page): Routing {
  const existing = routings.get(page);
  if (existing) return existing;
  const state: Routing = {
    registered: [],
    active: new Set(),
    pending: new Set(),
    settled: new WeakSet(),
    idle: [],
  };
  const settle = (request: Request) => {
    state.settled.add(request);
    if (!state.pending.delete(request) || state.pending.size) return;
    for (const resolve of state.idle.splice(0)) resolve();
  };
  page.on("requestfinished", settle);
  page.on("requestfailed", settle);
  routings.set(page, state);
  return state;
}

/**
 * Waits until no tracked handler is running and every request one took has
 * been answered. Handlers are counted as well as requests because a request
 * the page cancelled is settled while its handler may still be answering it;
 * requests are counted because an earlier handler may hold one before passing
 * it on to a tracked handler.
 */
async function drain(state: Routing): Promise<void> {
  for (;;) {
    if (state.active.size) await Promise.allSettled([...state.active]);
    else if (state.pending.size)
      await new Promise<void>((resolve) => {
        state.idle.push(resolve);
      });
    else return;
  }
}

/** page.route, with the handler tracked so `endRouting` can wait for it. */
export async function route(page: Page, url: string, handler: Handler): Promise<void> {
  const state = routing(page);
  const tracked: Handler = (route, request) => {
    if (!state.settled.has(request)) state.pending.add(request);
    const running = Promise.resolve().then(() => handler(route, request));
    state.active.add(running);
    return running.finally(() => state.active.delete(running));
  };
  state.registered.push({ url, handler: tracked });
  await page.route(url, tracked);
}

/**
 * Lets the fixture routes answer every request they took and removes them,
 * keeping a route that matches nothing so that interception stays on for a
 * handler that is still answering. Other routes are left as they are.
 */
async function settle(page: Page, state: Routing): Promise<void> {
  await drain(state);
  // A request may arrive between the drain and the removal; it is answered
  // while the route that matches nothing is installed.
  await page.route(keepAlive, (route) => route.fallback());
  for (const { url, handler } of state.registered.splice(0)) await page.unroute(url, handler);
  await drain(state);
}

/** Lets the fixture routes finish answering, then removes all of the page's routes. */
export async function endRouting(page: Page): Promise<void> {
  await settle(page, routing(page));
  await page.unrouteAll();
}

/**
 * Playwright's test, which also lets the fixture routes finish answering at
 * the end of a passing test: otherwise a handler still reading the page fails
 * with "Test ended" once it closes.
 */
export const test = base.extend<{ settledRoutes: void }>({
  settledRoutes: [
    async ({ page }, use, testInfo) => {
      await use();
      const state = routings.get(page);
      if (state?.registered.length && testInfo.status === testInfo.expectedStatus)
        await settle(page, state);
    },
    { auto: true },
  ],
});
