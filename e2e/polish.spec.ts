import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { App } from "./app";
import { copyDemo, invoke, nav, shot } from "./helpers";

test("the keyboard alone is enough, and trouble is explained", async () => {
  test.setTimeout(120_000);
  const app = new App();
  const music = copyDemo(app);
  const many = join(app.dataDir, "many");
  mkdirSync(many);
  for (let i = 0; i < 3000; i++) copyFileSync("fixtures/generated/tone.mp3", join(many, `${i}.mp3`));
  try {
    const page = await app.start();
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });
    await invoke(page, "add_folder", { path: music });
    await expect(page.getByText("25 tracks on 7 albums by 6 artists")).toBeVisible({ timeout: 20_000 });

    // Keyboard only: open Songs, walk the list, play, open its menu, close it again.
    const grid = page.getByRole("grid");
    await nav(page, "Songs").focus();
    await page.keyboard.press("Enter");
    await expect(grid).toBeVisible();
    for (let i = 0; i < 40 && !(await grid.evaluate((g) => g === document.activeElement)); i++) {
      await page.keyboard.press("Tab");
    }
    await expect(grid).toBeFocused();
    for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("now-playing")).toHaveText("Crease");
    await expect(page.getByTestId("position")).not.toHaveText("0:00");
    const started = Date.now();
    await shot(page, "11-keyboard");
    await page.keyboard.press("Shift+F10");
    await expect(page.getByRole("menuitem", { name: "Play now" })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(page.getByRole("menuitem", { name: "Play next" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(grid).toBeFocused();
    await page.keyboard.press("Control+m");
    await expect(page.getByRole("button", { name: "Mute" })).toBeVisible();
    await page.keyboard.press("Control+m");
    await expect(page.getByRole("button", { name: "Unmute" })).toBeVisible();

    // The smallest window with the queue open still fits everything.
    await page.keyboard.press("Control+q");
    await page.setViewportSize({ width: 820, height: 560 });
    for (const name of ["Home", "Songs", "Albums", "Settings"]) {
      await nav(page, name).click();
      await page.waitForTimeout(250);
      const overflow = await page.evaluate(() =>
        [document.documentElement, ...document.querySelectorAll("main, main *, section[aria-label=Player]")]
          .filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "hidden" && e.clientWidth > 0
            && getComputedStyle(e).display !== "inline")
          .map((e) => `${e.tagName}.${e.className} ${e.scrollWidth}>${e.clientWidth}`));
      await shot(page, `12-narrow-${name.toLowerCase()}`);
      expect.soft(overflow, name).toEqual([]);
      expect.soft(await page.evaluate(() => {
        const bar = document.querySelector("section[aria-label=Player]")!.getBoundingClientRect();
        const panes = [...document.querySelectorAll("main, aside")].map((e) => e.getBoundingClientRect().bottom);
        return bar.bottom <= innerHeight + 1 && panes.every((b) => b <= bar.top + 1);
      }), `${name}: nothing sits under the player`).toBe(true);
    }
    await page.setViewportSize({ width: 1280, height: 820 });

    // Reorder the queue by dragging.
    const queue = page.getByRole("complementary", { name: "Queue" });
    const inQueue = queue.getByRole("listitem");
    await queue.locator(".overflow-y-auto").evaluate((e) => e.scrollTo(0, 0));
    const moved = (await inQueue.nth(0).innerText()).split("\n")[0]!;
    await inQueue.nth(0).dragTo(inQueue.nth(2), { targetPosition: { x: 60, y: 45 } });
    await expect(inQueue.nth(2)).toContainText(moved);

    // Every output can be chosen, and playback carries on.
    await nav(page, "Settings").click();
    const output = page.getByLabel("Play through");
    const ids = await output.locator("option").evaluateAll((o) => o.map((x) => (x as HTMLOptionElement).value));
    for (const id of [...ids.slice(1), ""]) {
      await output.selectOption(id);
      await expect(output).toHaveValue(id);
      const before = await page.getByTestId("position").innerText();
      await expect(page.getByTestId("position")).not.toHaveText(before, { timeout: 8000 });
    }
    console.log(`switched through ${ids.length} outputs`);

    // Half of a 47-second track counts as a play.
    await nav(page, "Recently played").click();
    await expect(grid).toHaveAttribute("aria-rowcount", "2", { timeout: 30_000 });
    console.log(`play recorded after ${Math.round((Date.now() - started) / 1000)} s`);
    await nav(page, "Home").click();
    await expect(page.getByRole("heading", { name: "Played recently" })).toBeVisible();
    await page.waitForFunction(() => [...document.images].every((i) => i.complete));
    await shot(page, "13-home-played");

    // A file that went bad after it was scanned is named, and playback moves on.
    writeFileSync(join(music, "Harbour Lights/Slow Tide/01 Ebb.flac"), "not music any more");
    await nav(page, "Songs").click();
    await page.getByRole("gridcell", { name: "Ebb", exact: true }).dblclick();
    await expect(page.getByRole("alert")).toContainText("“Ebb” can't be played. The file is damaged, or");
    await expect(page.getByTestId("now-playing")).toHaveText("Lantern");
    await shot(page, "14-bad-file");

    // A scan can be stopped, and a folder removed without touching its files.
    await nav(page, "Settings").click();
    await invoke(page, "add_folder", { path: many });
    await page.getByRole("button", { name: "Stop scanning" }).click();
    await expect(page.getByText("Scan stopped. What was found is in your library.")).toBeVisible();
    await shot(page, "15-stopped");
    await page.getByRole("button", { name: `Remove ${many}` }).click();
    await page.getByRole("button", { name: "Remove folder" }).click();
    await expect(page.getByText(many)).toHaveCount(0);
    await nav(page, "Songs").click();
    await expect(grid).toHaveAttribute("aria-rowcount", "26");
  } catch (error) {
    await shot(app.page, "failure").catch(() => {});
    throw error;
  } finally {
    await app.dispose();
  }
});
