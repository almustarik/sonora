import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { App } from "./app";
import { copyDemo, invoke, nav } from "./helpers";

/** Takes the website's pictures from the real app. Run: pnpm exec playwright test -c playwright.site.config.ts */
test("pictures for the website", async () => {
  test.setTimeout(90_000);
  const app = new App();
  const music = copyDemo(app);
  mkdirSync("site/images", { recursive: true });
  const save = (name: string, png: Buffer, width: number) =>
    execFileSync(
      "ffmpeg",
      ["-loglevel", "error", "-y", "-i", "-", "-vf", `scale=${width}:-2:flags=lanczos`, "-quality", "88", `site/images/${name}.webp`],
      { input: png },
    );
  try {
    const page = await app.start();
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });
    await invoke(page, "add_folder", { path: music });
    await expect(page.getByText("25 tracks on 7 albums by 6 artists")).toBeVisible({ timeout: 20_000 });
    for (const title of ["Coffee and Rain", "Lantern", "Ebb"]) {
      const [track] = ((await invoke(page, "search", { text: title })) as { tracks: { id: number }[] }).tracks;
      await invoke(page, "set_favourite", { id: track!.id, on: true }).catch(() => {});
    }
    await invoke(page, "create_playlist", { name: "Sunday morning", trackIds: [1, 5, 9] });
    await invoke(page, "create_playlist", { name: "Night drive", trackIds: [2, 6] });
    await nav(page, "Songs").click();
    await page.getByRole("gridcell", { name: "Coffee and Rain", exact: true }).dblclick();
    await expect(page.getByTestId("now-playing")).toHaveText("Coffee and Rain");
    await page.waitForTimeout(4500);
    await save("songs", await page.screenshot(), 2000);
    await nav(page, "Albums").click();
    await page.mouse.move(5, 5);
    await page.waitForTimeout(600);
    await invoke(page, "player_action", { action: { type: "volume", volume: 0.7 } });
    await invoke(page, "player_action", { action: { type: "pause" } });
    await page.waitForTimeout(600);
    await save("albums", await page.screenshot(), 2400);
    await nav(page, "Settings").click();
    await page.getByLabel("Preset").selectOption("Quiet listening");
    await page.evaluate("document.activeElement?.blur()");
    await page.waitForTimeout(400);
    await save("equaliser", await page.getByRole("group", { name: "Equaliser bands" }).screenshot(), 1200);
  } finally {
    await app.dispose();
  }
});
