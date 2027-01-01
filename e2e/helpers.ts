import { execFileSync } from "node:child_process";
import { cpSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";
import type { Page } from "@playwright/test";
import type { App } from "./app";

const demo = resolve("fixtures/generated/demo");

export const shot = (page: Page, name: string) => page.screenshot({ path: `test-results/${name}.png` });

/** Calls the backend directly, for what would otherwise need a system dialog. */
export const invoke = (page: Page, command: string, args: object = {}) =>
  page.evaluate(
    ([c, a]) =>
      (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: object) => Promise<unknown> } })
        .__TAURI_INTERNALS__.invoke(c as string, a as object),
    [command, args] as const,
  );

/** Copies the invented demo albums beside the app's data, making them first if needed. */
export function copyDemo(app: App) {
  if (!existsSync(join(demo, ".complete-v1"))) {
    execFileSync("C:/Program Files/Git/bin/bash.exe", ["scripts/make-demo-library.sh"], { stdio: "inherit" });
  }
  const music = join(app.dataDir, "music");
  cpSync(demo, music, { recursive: true });
  return music;
}

export const nav = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("button", { name, exact: true });
