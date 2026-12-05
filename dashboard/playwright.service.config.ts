import process from "node:process";
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "service.acceptance.ts",
  workers: 1,
  timeout: 180_000,
  expect: { timeout: 15_000 },
  outputDir: process.env.MASH_BROWSER_ARTIFACTS ?? "../../mash-artifacts/dashboard-service-browser",
  use: {
    headless: true,
    actionTimeout: 15_000,
    screenshot: "only-on-failure",
    trace: "retain-on-failure",
  },
  projects: [
    { name: "desktop-chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "phone-webkit", use: { ...devices["iPhone 13"] } },
  ],
});
