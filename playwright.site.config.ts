import { defineConfig } from "@playwright/test";

/** Takes the pictures on the website: pnpm exec playwright test -c playwright.shots.config.ts */
export default defineConfig({
  testDir: "e2e",
  testMatch: "*.shots.ts",
  workers: 1,
  timeout: 180_000,
  reporter: "list",
});
