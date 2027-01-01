import { defineConfig } from "@playwright/test";

/** Measures the release app at scale: pnpm exec playwright test -c playwright.perf.config.ts */
export default defineConfig({
  testDir: "e2e",
  testMatch: "*.perf.ts",
  workers: 1,
  timeout: 180_000,
  reporter: "list",
});
