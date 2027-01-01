import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { App } from "./app";
import { copyDemo, invoke, nav, shot } from "./helpers";

/** What Windows shows for the player with this title, optionally after pressing one of its buttons. */
const windows = (title: string, press = "read") => {
  const out = execFileSync("powershell", [
    "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "e2e/media.ps1", "-Title", title, "-Do", press,
  ]).toString().trim();
  return out ? JSON.parse(out) : null;
};

test("sound settings last, Windows can control playback, and faults are reported", async () => {
  test.setTimeout(90_000);
  const app = new App();
  const music = copyDemo(app);
  try {
    let page = await app.start();
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });
    await invoke(page, "add_folder", { path: music });
    await expect(page.getByText("25 tracks on 7 albums by 6 artists")).toBeVisible({ timeout: 20_000 });
    await nav(page, "Songs").click();
    await page.getByRole("gridcell", { name: "Ebb", exact: true }).dblclick();
    await expect(page.getByTestId("now-playing")).toHaveText("Ebb");
    await expect(page.getByRole("button", { name: "Pause", exact: true })).toBeVisible();

    await expect.poll(() => windows("Ebb"), { timeout: 20_000 }).toMatchObject({
      artist: "Harbour Lights", album: "Slow Tide", status: "Playing", cover: true,
    });
    expect(windows("Ebb").seconds).toBeGreaterThan(30);
    windows("Ebb", "toggle");
    await expect(page.getByRole("button", { name: "Play", exact: true }).last()).toBeVisible();
    windows("Ebb", "next");
    await expect(page.getByTestId("now-playing")).not.toHaveText("Ebb");

    await nav(page, "Settings").click();
    await page.getByLabel("Even out the volume").selectOption("Between albums");
    await page.getByLabel("Preset").selectOption("More bass");
    await expect(page.getByLabel("Equaliser", { exact: true })).toBeChecked();
    const band = page.getByLabel("1 kilohertz");
    await band.focus();
    await page.keyboard.press("ArrowUp");
    await expect(band).toHaveValue("1");
    await expect(page.getByLabel("Preset").locator("option:checked")).toHaveText("Your own");
    await band.scrollIntoViewIfNeeded();
    await shot(page, "19-sound");

    // Something breaks in the interface.
    await page.evaluate("void setTimeout(() => { throw new Error('made to fail') }, 0)");
    await expect
      .poll(() => readdirSync(join(app.dataDir, "logs")).filter((f) => f.startsWith("fault-new-")).length)
      .toBe(1);

    await app.close();
    page = await app.start();
    await expect(page.getByText("Sonora ran into a problem last time.")).toBeVisible();
    await shot(page, "20-fault");
    const report = readdirSync(join(app.dataDir, "logs")).find((f) => f.startsWith("fault-"))!;
    expect(readFileSync(join(app.dataDir, "logs", report), "utf8")).toContain("made to fail");
    await nav(page, "Settings").click();
    await expect(page.getByLabel("Even out the volume")).toHaveValue("album");
    await expect(page.getByLabel("1 kilohertz")).toHaveValue("1");
    await expect(page.getByLabel("31 hertz")).toHaveValue("6");
  } catch (error) {
    await shot(app.page, "failure").catch(() => {});
    throw error;
  } finally {
    await app.dispose();
  }
});
