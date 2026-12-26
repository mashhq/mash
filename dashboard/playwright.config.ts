import { createHash } from "node:crypto";
import process from "node:process";
import { defineConfig } from "@playwright/test";

// Each checkout runs its dev server on a port of its own, derived from its
// path, so browser tests in two worktrees can run at once. Workers load this
// file again, so the port is computed rather than picked at random.
// MASH_DASHBOARD_E2E_PORT names one instead.
function checkoutPort(): number {
  const named = Number(process.env.MASH_DASHBOARD_E2E_PORT);
  if (Number.isInteger(named) && named > 0) return named;
  const digest = createHash("sha256")
    .update(import.meta.dirname)
    .digest();
  return 42_000 + (digest.readUInt16BE(0) % 1000);
}

const liveUrl = process.env.MASH_DASHBOARD_URL;
const port = checkoutPort();
const baseURL = liveUrl || `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: "./e2e",
  testMatch: liveUrl ? "**/*.live.ts" : "**/*.spec.ts",
  workers: 1,
  // Inside the checkout, so runs in two worktrees never share or clear it.
  outputDir: process.env.MASH_BROWSER_ARTIFACTS ?? "test-results",
  use: {
    baseURL,
    headless: true,
    ...(process.env.MASH_BROWSER_EXECUTABLE
      ? { launchOptions: { executablePath: process.env.MASH_BROWSER_EXECUTABLE } }
      : {}),
  },
  ...(liveUrl
    ? {}
    : {
        webServer: [
          {
            command: `pnpm run dev --host 127.0.0.1 --port ${port} --strictPort`,
            url: baseURL,
            reuseExistingServer: false,
          },
          // The demo specs (macro-surfaces, bondito-band) drive the demo
          // build at its fixed address; start it with the suite so the
          // specs run from a clean checkout too.
          {
            command: "pnpm run dev:demo --host 127.0.0.1 --port 8000 --strictPort",
            url: "http://127.0.0.1:8000/demo/",
            reuseExistingServer: false,
          },
        ],
      }),
});
