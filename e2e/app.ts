import { type ChildProcess, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { type Browser, type Page, chromium } from "@playwright/test";

const PORT = 9333;
const EXE = resolve(process.env.SONORA_EXE ?? "target/debug/sonora.exe");

/** Runs the real app against a throwaway library and attaches to its window. */
export class App {
  readonly dataDir = mkdtempSync(join(tmpdir(), "sonora-e2e-"));
  page!: Page;
  private browser?: Browser;
  private process?: ChildProcess;

  async start(): Promise<Page> {
    this.process = spawn(EXE, [], {
      env: {
        ...process.env,
        SONORA_DATA_DIR: this.dataDir,
        WEBVIEW2_USER_DATA_FOLDER: join(this.dataDir, "webview"),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      },
      stdio: "ignore",
    });
    for (let attempt = 0; ; attempt++) {
      try {
        this.browser = await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`);
        const page = this.browser.contexts()[0]?.pages()[0];
        if (page) {
          await page.getByRole("navigation").waitFor();
          this.page = page;
          return page;
        }
      } catch (error) {
        if (attempt > 100 || this.process.exitCode !== null) throw error;
      }
      await new Promise((done) => setTimeout(done, 100));
    }
  }

  /** Closes the window normally, so the app saves and exits by itself. */
  async close() {
    const child = this.process;
    const gone = new Promise((done) => child?.once("exit", done));
    await this.page
      .evaluate(() =>
        (window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string, a: object) => Promise<unknown> } })
          .__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" }),
      )
      .catch(() => {});
    await gone;
    await this.browser?.close().catch(() => {});
  }

  async stop() {
    await this.browser?.close().catch(() => {});
    const child = this.process;
    if (child && child.exitCode === null) {
      const gone = new Promise((done) => child.once("exit", done));
      child.kill();
      await gone;
    }
  }

  async dispose() {
    await this.stop();
    rmSync(this.dataDir, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
}
