import { renameSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { App } from "./app";
import { copyDemo, invoke, nav as navigate, shot } from "./helpers";

test("a new listener can go from an empty library to a playlist that survives a restart", async () => {
  const app = new App();
  const music = copyDemo(app);
  try {
    let page = await app.start();
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });
    const nav = (name: string) => navigate(page, name);
    const row = (title: string) => page.getByRole("row", { name: title });

    await expect(page.getByRole("heading", { name: "Bring in your music" })).toBeVisible();
    await shot(page, "1-first-run");
    await invoke(page, "add_folder", { path: music });
    await expect(page.getByText("25 tracks on 7 albums by 6 artists")).toBeVisible({ timeout: 20_000 });
    await shot(page, "2-home");

    await nav("Songs").click();
    await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "26");
    await row("Night Ferry").dblclick();
    await expect(page.getByTestId("now-playing")).toHaveText("Night Ferry");
    await expect(page.getByRole("button", { name: "Pause" })).toBeVisible();
    await expect(page.getByTestId("position")).not.toHaveText("0:00");

    // Seek with the dial, from the keyboard.
    const dial = page.getByRole("slider", { name: "Position in track" });
    await dial.fill("50000");
    await dial.blur();
    await expect(page.getByTestId("position")).toHaveText(/0:5\d/);
    await shot(page, "3-songs");
    await page.getByRole("heading", { name: "Songs" }).click();
    await page.keyboard.press("Space");
    await expect(page.getByRole("button", { name: "Play", exact: true }).last()).toBeVisible();

    await page.keyboard.press("Control+f");
    await page.keyboard.type("etude");
    await expect(page.getByTestId("results")).toHaveAttribute("data-for", "etude");
    await expect(page.getByRole("button", { name: /^Play .* étude$/ })).toHaveCount(4);
    await shot(page, "4-search");
    await page.keyboard.press("Escape");

    await nav("Songs").click();
    await row("Ebb").click();
    await row("Lantern").click({ modifiers: ["Control"] });
    await row("Lantern").click({ button: "right" });
    await shot(page, "5-menu");
    await page.getByRole("menuitem", { name: "Add to playlist…" }).click();
    await page.getByRole("button", { name: "New playlist" }).last().click();
    await page.getByLabel("Playlist name").fill("Evening");
    await page.getByRole("button", { name: "Create" }).click();
    await expect(page.getByRole("heading", { name: "Evening" })).toBeVisible();
    await expect(page.getByRole("grid")).toHaveAttribute("aria-rowcount", "3");
    const titles = () => page.getByRole("row").locator("[role=gridcell]:nth-child(2)").allInnerTexts();
    expect(await titles()).toEqual(["Ebb", "Lantern"]);
    await row("Ebb").click();
    await page.getByRole("grid").press("Alt+ArrowDown");
    await expect.poll(titles).toEqual(["Lantern", "Ebb"]);
    await row("Ebb").hover();
    await page.getByRole("button", { name: "Add Ebb to favourites" }).click();
    await shot(page, "6-playlist");

    await nav("Albums").click();
    await expect(page.getByRole("list", { name: "Albums" }).getByRole("button")).toHaveCount(7);
    await shot(page, "7-albums");
    await page.getByRole("button", { name: /Kitchen Radio/ }).click();
    await expect(page.getByRole("heading", { name: "Kitchen Radio" })).toBeVisible();
    await page.getByRole("button", { name: "Show the queue" }).click();
    await page.getByRole("main").getByRole("button", { name: "Play", exact: true }).click();
    await expect(page.getByTestId("now-playing")).toHaveText("Sunday Plates");
    await expect(page.getByRole("complementary", { name: "Queue" }).getByRole("listitem")).toHaveCount(5);
    await shot(page, "8-album");
    await nav("Artists").click();
    await shot(page, "9-artists");
    await nav("Settings").click();
    await expect(page.getByText(music)).toBeVisible();
    await shot(page, "10-settings");

    // Close the way a listener does, so the session is saved, and lose a file meanwhile.
    await dial.fill("20000");
    await dial.blur();
    await page.keyboard.press("Space");
    await app.close();
    renameSync(join(music, "Harbour Lights/Slow Tide/01 Ebb.flac"), join(app.dataDir, "gone.flac"));
    page = await app.start();
    await expect(page.getByTestId("now-playing")).toHaveText("Sunday Plates");
    await expect(page.getByTestId("position")).toHaveText(/0:2\d/);
    await expect(page.getByRole("button", { name: "Unmute" })).toBeVisible();
    await nav("Favourites").click();
    await expect(row("Ebb")).toContainText("File missing");
    await nav("Evening").click();
    await expect.poll(titles).toEqual(["Lantern", "Ebb\nFile missing"]);
  } catch (error) {
    await shot(app.page, "failure").catch(() => {});
    throw error;
  } finally {
    await app.dispose();
  }
});
