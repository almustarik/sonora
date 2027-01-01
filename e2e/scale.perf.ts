import { execFileSync } from "node:child_process";
import { cpSync } from "node:fs";
import { join, resolve } from "node:path";
import { type Page, test } from "@playwright/test";
import { App } from "./app";
import { invoke, nav } from "./helpers";

const TRACKS = Number(process.env.SONORA_TRACKS ?? 100_000);
const bench = resolve("target/release/examples/bench_library.exe");

const median = (n: number[]) => [...n].sort((a, b) => a - b)[Math.floor(n.length / 2)]!;
const line = (what: string, n: number[], unit = "ms") =>
  console.log(`  ${what.padEnd(38)} median ${median(n).toFixed(0)} ${unit}, worst ${Math.max(...n).toFixed(0)} ${unit}`);

/** From starting the process to the first paint of the interface. */
const firstPaint = (page: Page, spawned: number) =>
  page.evaluate(async (from) => {
    const paint = () => performance.getEntriesByName("first-contentful-paint")[0];
    while (!paint()) await new Promise((done) => setTimeout(done, 5));
    return performance.timeOrigin + paint()!.startTime - from;
  }, spawned);

/** Runs `act` in the page and waits until `ready` is true and painted. Sent as text because the page forbids eval. */
const until = (page: Page, act: string, ready: string) =>
  page.evaluate<number>(`new Promise((done) => {
    const from = performance.now();
    (() => { ${act} })();
    const look = () => requestAnimationFrame((${ready}) ? () => done(performance.now() - from) : look);
    look();
  })`);

/** Memory and processor time of the app and its web view, from Windows. */
function usage(dataDir: string) {
  const out = execFileSync("powershell.exe", ["-NoProfile", "-Command", `
    $all = Get-CimInstance Win32_Process -Filter "Name='sonora.exe' OR Name='msedgewebview2.exe'"
    $mine = $all | Where-Object { $_.Name -eq 'sonora.exe' -or $_.CommandLine -like '*${dataDir.split(/[\\/]/).at(-1)}*' }
    $m = ($mine | Measure-Object PrivatePageCount -Sum).Sum
    $app = ($mine | Where-Object Name -eq 'sonora.exe' | Measure-Object PrivatePageCount -Sum).Sum
    $t = ($mine | ForEach-Object { $_.KernelModeTime + $_.UserModeTime } | Measure-Object -Sum).Sum
    "$m $app $t"`], { encoding: "utf8" });
  const [all, own, time] = out.trim().split(" ").map(Number);
  return { mb: all! / 1048576, ownMb: own! / 1048576, cpuMs: time! / 10_000 };
}

test(`the release app with ${TRACKS} tracks`, async () => {
  const app = new App();
  execFileSync(bench, [String(TRACKS), "--keep", app.dataDir], { stdio: "ignore" });
  cpSync("fixtures/generated/demo", join(app.dataDir, "music"), { recursive: true });
  try {
    const starts: number[] = [];
    let page!: Page;
    for (let n = 0; n < 5; n++) {
      if (n) await app.close();
      const spawned = Date.now();
      page = await app.start();
      starts.push(await firstPaint(page, spawned));
    }
    console.log(`\n  start to first paint: first ${starts[0]!.toFixed(0)} ms, then ${starts.slice(1).map((s) => s.toFixed(0)).join(", ")} ms`);
    await invoke(page, "player_action", { action: { type: "volume", volume: 0 } });

    const click = (name: string) => `[...document.querySelectorAll("nav button")].find((b) => b.textContent === "${name}").click()`;
    for (const [name, ready] of [
      ["Songs", `document.querySelectorAll("[role=row] [role=gridcell]").length > 40`],
      ["Albums", `document.querySelectorAll("[role=listitem] button").length > 8`],
      ["Artists", `document.querySelectorAll("[role=listitem] button").length > 8`],
    ] as const) {
      const runs: number[] = [];
      for (let n = 0; n < 7; n++) {
        await until(page, click("Settings"), `document.querySelector("h1")?.textContent === "Settings"`);
        runs.push(await until(page, click(name), ready));
      }
      line(`open ${name}`, runs);
    }

    await nav(page, "Songs").click();
    const frames = await page.evaluate(() => new Promise<number[]>((done) => {
      const box = document.querySelector("[role=grid]")!.parentElement!;
      const gaps: number[] = [];
      let last = performance.now();
      const step = (now: number) => {
        gaps.push(now - last);
        last = now;
        box.scrollTop += 180;
        gaps.length < 400 ? requestAnimationFrame(step) : done(gaps.slice(5));
      };
      requestAnimationFrame(step);
    }));
    line("frame while scrolling", frames);
    console.log(`  frames over 34 ms while scrolling: ${frames.filter((f) => f > 34).length} of ${frames.length}`);
    const jumps: number[] = [];
    for (const part of [0.9, 0.2, 0.55, 0.99, 0.4]) {
      jumps.push(await until(page,
        `const b = document.querySelector("[role=grid]").parentElement; b.scrollTop = b.scrollHeight * ${part}`,
        `[...document.querySelectorAll("[role=row][data-index]")].every((r) => r.children.length > 0) && Math.abs(Number(document.querySelector("[role=row][data-index]").dataset.index) * 52 - document.querySelector("[role=grid]").parentElement.scrollTop) < 3000`));
    }
    line("jump to a far part of the list", jumps);

    const searches: number[] = [];
    for (const text of ["amber", "bjork", "ghost riv", "a", "silver ec"]) {
      searches.push(await until(page,
        `const i = document.querySelector("#search"); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(i, "${text}"); i.dispatchEvent(new Event("input", { bubbles: true }))`,
        `document.querySelector("[data-testid=results]")?.dataset.for === "${text}"`));
    }
    line("typing to search results", searches);

    await invoke(page, "add_folder", { path: join(app.dataDir, "music") });
    await page.getByText(/25 tracks added/).waitFor();
    await page.locator("#search").fill("Mara Okonedo");
    await page.getByRole("button", { name: "Play Coffee and Rain" }).waitFor();
    const plays: number[] = [];
    for (const title of ["Coffee and Rain", "Back Door Blues", "One More Verse", "Coffee and Rain", "Sunday Plates"]) {
      plays.push(await until(page, `document.querySelector('[aria-label="Play ${title}"]').click()`,
        `document.querySelector("[data-testid=now-playing]")?.textContent === "${title}" && !!document.querySelector('[aria-label="Pause"]')`));
      await page.waitForTimeout(600);
    }
    line("click to playing shown", plays);

    const measure = async (what: string, seconds: number) => {
      const before = usage(app.dataDir);
      const from = Date.now();
      await page.waitForTimeout(seconds * 1000);
      const after = usage(app.dataDir);
      const share = (after.cpuMs - before.cpuMs) / (Date.now() - from) * 100;
      console.log(`  ${what.padEnd(38)} ${share.toFixed(2)}% of one core, ${after.mb.toFixed(0)} MB in all, ${after.ownMb.toFixed(0)} MB of it Sonora itself`);
    };
    await measure("while playing", 10);
    await page.getByRole("button", { name: "Pause" }).click();
    await page.waitForTimeout(3000);
    await measure("paused, doing nothing", 15);
  } finally {
    await app.dispose();
  }
});
