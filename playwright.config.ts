import { defineConfig } from "@playwright/test";

// The tests drive the real desktop app, so they run one at a time.
export default defineConfig({
  testDir: "e2e",
  workers: 1,
  timeout: 60_000,
  reporter: "list",
});
