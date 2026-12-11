import { createHash } from "node:crypto";
import process from "node:process";
import { defineConfig } from "@playwright/test";

// Each checkout serves the site on a port of its own, derived from its path,
// so browser tests in two worktrees can run at once. Workers load this file
// again, so the port is computed rather than picked at random.
// MASH_SITE_E2E_PORT names one instead.
function checkoutPort(): number {
  const named = Number(process.env.MASH_SITE_E2E_PORT);
  if (Number.isInteger(named) && named > 0) return named;
  const digest = createHash("sha256")
    .update(import.meta.dirname)
    .digest();
  return 43_000 + (digest.readUInt16BE(0) % 1000);
}

const port = checkoutPort();
const baseURL = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: "./tests",
  workers: 1,
  use: {
    baseURL,
  },
  webServer: {
    command: `pnpm exec astro preview --ignore-lock --host 127.0.0.1 --port ${port}`,
    url: baseURL,
    reuseExistingServer: false,
  },
});
