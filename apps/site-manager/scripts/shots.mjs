// Screenshots of Vesper Site Manager's pages against Oriel's stub server (apps/oriel/test/stub/:
// its site, Codex and update routes), for design reviews.
//
//   npm run shots [-- <output folder>]
//
// Linux only for now: it drives the headless Chromium shell that Playwright installed on the
// build machine. Set ORIEL_CHROMIUM to another Chromium / Chrome binary elsewhere.
//
// - Builds `dist/` first unless SITE_MANAGER_SHOTS_NO_BUILD=1.
// - Output folder: the first argument, else SITE_MANAGER_SHOTS_DIR, else
//   <tmp>/site-manager-shots. The PNGs are never committed.
// - Each area (scripts/shots/<area>.mjs) at 1440×900 and at the window's smallest size is a job
//   of its own (Oriel's scripts/shotsRun.mjs), side by side. SHOTS_PICTURES=failed keeps only the
//   pictures of failed steps.
// - SITE_MANAGER_SHOTS_ONLY=pages,updates: only those areas.
// - Every area default-exports `async (ctx) => {}` and starts on Devices, in the server machine's
//   own browser. `ctx`: `page` (Playwright), `w`, `h`, `stub`, `ctl(area, body)` (the stub's
//   controls), `shot(name)`, `shotOf(page, name)`, `watch(page)` (whose picture a failed step
//   takes), `settle(ms)`, `step(label, fn)`, `go(id)` (a page of the left navigation) and
//   `reopen(id)` (loads the app again on that page).
// - A step that fails prints a "shots: " line (the checks count them) and the run goes on.

import { execSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import { picturesOf, splitRun } from "../../oriel/scripts/shotsRun.mjs";
import { startStub } from "../../oriel/test/stub/server.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(process.argv[2] ?? process.env.SITE_MANAGER_SHOTS_DIR ?? join(tmpdir(), "site-manager-shots"));
const CHROMIUM =
  process.env.ORIEL_CHROMIUM ??
  join(homedir(), ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell");
const SIZES = [
  [1440, 900],
  [1000, 640],
];
const only = process.env.SITE_MANAGER_SHOTS_ONLY?.split(",");
const AREAS = readdirSync(join(ROOT, "scripts/shots"))
  .filter((f) => f.endsWith(".mjs"))
  .map((f) => f.slice(0, -4))
  .filter((a) => !only || only.includes(a));

const job = await splitRun({
  script: import.meta.url,
  out: OUT,
  jobs: AREAS.flatMap((a) => SIZES.map(([w]) => `${w}:${a}`)),
  atOnce: 6,
  build: () => {
    if (process.env.SITE_MANAGER_SHOTS_NO_BUILD !== "1") execSync("npm run build", { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  },
});
const [w, h] = SIZES.find(([w]) => job.startsWith(`${w}:`));
const area = job.slice(job.indexOf(":") + 1);
const { shot, step, watch, finish } = picturesOf(OUT, w);

const stub = await startStub({ dist: join(ROOT, "dist") });
const browser = await chromium.launch({ executablePath: CHROMIUM });
const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
const page = await context.newPage();
watch(page);
page.on("console", (m) => {
  if (m.type() === "error" && !/WebSocket|ERR_EMPTY_RESPONSE|ERR_CONNECTION|50[13]|40[0-9]|423/.test(m.text())) console.error(`[${w}] console: ${m.text()}`);
});
page.on("pageerror", (e) => console.error(`[${w}] page error: ${e.message}\n${e.stack}`));

const ctl = (a, body) => fetch(`${stub.url}/api/v1/__stub/${a}`, { method: "POST", body: JSON.stringify(body) });
async function settle(ms = 400) {
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(ms);
}
const go = async (id) => {
  await page.getByTestId(`nav-${id}`).click();
  await page.mouse.move(w - 5, h - 5);
  await settle();
};
const reopen = async (id) => {
  await page.goto(`${stub.url}/#/${id}`);
  await page.reload();
  await page.getByTestId(`nav-${id}`).waitFor({ timeout: 8000 });
  await settle();
};

await ctl("site", { local: true });
await reopen("devices");
const { default: run } = await import(pathToFileURL(join(ROOT, "scripts/shots", `${area}.mjs`)).href);
await run({ page, w, h, stub, ctl, shot: (n) => shot(page, n), shotOf: shot, settle, step, go, reopen, watch });
await browser.close();
await stub.close();
await finish();
