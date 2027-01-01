import { copyFileSync, existsSync, mkdirSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { App } from "./app";
import { copyDemo, invoke, nav, shot } from "./helpers";

test("playlists survive moved files, a removed folder and a ruined library", async () => {
  test.setTimeout(90_000);
  const app = new App();
  const music = copyDemo(app);
  const library = join(app.dataDir, "library.db");
  try {
    let page = await app.start();
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });
    await invoke(page, "add_folder", { path: music });
    await expect(page.getByText("25 tracks on 7 albums by 6 artists")).toBeVisible({ timeout: 20_000 });
    const grid = page.getByRole("grid");
    await nav(page, "Songs").click();
    await page.getByRole("gridcell", { name: "Ebb", exact: true }).hover();
    await page.getByRole("button", { name: "Add Ebb to favourites" }).click();
    await page.getByRole("gridcell", { name: "Ebb", exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Add to playlist…" }).click();
    await page.getByRole("button", { name: "New playlist" }).last().click();
    await page.getByLabel("Playlist name").fill("Evening");
    await page.getByRole("button", { name: "Create" }).click();
    await expect(grid).toHaveAttribute("aria-rowcount", "2");

    // The file is moved and renamed while Sonora is open.
    mkdirSync(join(music, "Sorted"));
    renameSync(join(music, "Harbour Lights/Slow Tide/01 Ebb.flac"), join(music, "Sorted/Ebb (live).flac"));
    await nav(page, "Settings").click();
    await page.getByRole("button", { name: "Check for changes" }).click();
    await expect(page.getByText("Scan finished: 1 moved.")).toBeVisible();

    // The folder is removed by mistake.
    await page.getByRole("button", { name: `Remove ${music}` }).click();
    await shot(page, "16-remove");
    await page.getByRole("button", { name: "Remove folder" }).click();
    await expect(page.getByText("Folder removed.")).toBeVisible();
    await shot(page, "17-undo");
    await nav(page, "Evening").click();
    await expect(page.getByText("This playlist is empty")).toBeVisible();
    await page.getByRole("button", { name: "Undo" }).click();
    await expect(page.getByRole("gridcell", { name: "Ebb", exact: true })).toBeVisible({ timeout: 20_000 });
    await nav(page, "Favourites").click();
    await expect(page.getByRole("gridcell", { name: "Ebb", exact: true })).toBeVisible();
    await page.getByRole("gridcell", { name: "Ebb", exact: true }).dblclick();
    await expect(page.getByTestId("now-playing")).toHaveText("Ebb");

    // The library file is ruined while Sonora is closed, with a copy from earlier to go back to.
    await app.close();
    mkdirSync(join(app.dataDir, "backups"), { recursive: true });
    copyFileSync(library, join(app.dataDir, "backups", `library-${Date.now()}.db`));
    writeFileSync(library, "ruined ".repeat(2000));
    page = await app.start();
    await expect(page.getByRole("dialog", { name: "Your library was restored" })).toBeVisible();
    await shot(page, "18-restored");
    const kept = await page.getByRole("dialog").locator("p").last().innerText();
    expect(existsSync(join(kept, "library.db"))).toBe(true);
    await page.getByRole("button", { name: "Continue" }).click();
    await nav(page, "Evening").click();
    await expect(page.getByRole("gridcell", { name: "Ebb", exact: true })).toBeVisible();
  } catch (error) {
    await shot(app.page, "failure").catch(() => {});
    throw error;
  } finally {
    await app.dispose();
  }
});
