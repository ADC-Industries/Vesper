// Screenshots of Oriel's screens against the stub server (test/stub/), for design reviews.
//
//   npm run shots [-- <output folder>]
//
// Linux only for now: it drives the headless Chromium shell that Playwright installed on the
// build machine. Set ORIEL_CHROMIUM to another Chromium / Chrome binary elsewhere.
//
// - Builds `dist/` first unless ORIEL_SHOTS_NO_BUILD=1.
// - Output folder: the first argument, else ORIEL_SHOTS_DIR, else <tmp>/oriel-shots. The PNGs are
//   never committed.
// - Each page at each size is a job of its own (scripts/shotsRun.mjs), many side by side.
//   SHOTS_JOBS=<n> changes how many run at once.
// - SHOTS_PICTURES=failed clicks through everything but keeps only the pictures of failed steps
//   (the full check runs this way); without it every picture is written, for looking at them.
// - ORIEL_SHOTS_ONLY=library,site: only those pages ("start": the screens in this file).
// - SHOTS_SIZES=1440x900,1280x720: these window sizes instead (each width once).
// - Every screen at 1920×1080 and 1366×768: connect (unreachable, pairing, key revoked), the Show
//   page (header and status bar), the Oriel menu's panes, the connection pill,
//   the "?" list, Edit, Reflow and every page button's page, toasts, the offline and reconnected
//   banners. Synthetic data only (test/stub/fixtures and the notices below).
// - Browser console errors and page errors are printed to stderr.
// - Each page's own shots are in `scripts/shots/<page>.mjs` (one file per page, so parallel lanes
//   don't edit the same file). Every file there default-exports `async (ctx) => {}`; it starts on
//   the Show page (playlist open, a presentation selected) with a stub server and a browser window
//   of its own, so the order of the pages never matters.
//   `ctx`: `page` (Playwright), `w`, `h`, `stub`, `shot(name)` (writes `<w>-<name>.png`),
//   `shotOf(otherPage, name)`,
//   `settle(ms)`, `esc()`, `step(label, fn)` and `openPage(name)` (clicks a header page button).

import { execSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import { slideSvg, startStub } from "../test/stub/server.mjs";
import { capture, picturesOf, splitRun } from "./shotsRun.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(process.argv[2] ?? process.env.ORIEL_SHOTS_DIR ?? join(tmpdir(), "oriel-shots"));
const CHROMIUM =
  process.env.ORIEL_CHROMIUM ??
  join(homedir(), ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell");
// SHOTS_SIZES=1440x900,1280x720: other window sizes.
const SIZES = process.env.SHOTS_SIZES?.split(",").map((s) => s.split("x").map(Number)) ?? [
  [1920, 1080],
  [1366, 768],
];

// The pages' own shots (scripts/shots/*.mjs), and "start": the screens in this file.
const only = process.env.ORIEL_SHOTS_ONLY?.split(",");
const PAGES = readdirSync(join(ROOT, "scripts/shots"))
  .filter((f) => f.endsWith(".mjs"))
  .map((f) => f.slice(0, -4));

/** About how long a page takes: its number of shots. */
const weight = (p) => (p === "start" ? 20 : (readFileSync(join(ROOT, "scripts/shots", `${p}.mjs`), "utf8").match(/shot(Of)?\(/g)?.length ?? 0));

const job = await splitRun({
  script: import.meta.url,
  out: OUT,
  jobs: ["start", ...PAGES]
    .filter((p) => !only || only.includes(p))
    .sort((a, b) => weight(b) - weight(a))
    .flatMap((p) => SIZES.map(([w]) => `${w}:${p}`)),
  atOnce: 16,
  build: () => {
    if (process.env.ORIEL_SHOTS_NO_BUILD !== "1") execSync("npm run build", { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  },
});
const [w, h] = SIZES.find(([w]) => job.startsWith(`${w}:`));
const name = job.slice(job.indexOf(":") + 1);
const { shot, step, watch, finish } = picturesOf(OUT, w);

const browser = await chromium.launch({ executablePath: CHROMIUM });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// The live preview: the live slide of the fixtures drawn as a JPEG by the browser.
async function makePreviewJpeg() {
  const page = await browser.newPage({ viewport: { width: 640, height: 360 } });
  const state = JSON.parse(readFileSync(join(ROOT, "test/stub/fixtures/ws__state.json"), "utf8")).state;
  const live = state.layers.slide;
  const doc = JSON.parse(readFileSync(join(ROOT, `test/stub/fixtures/presentations__${live.presentation}.json`), "utf8"));
  const slide = doc.sections.flatMap((s) => s.slides).find((s) => s.id === live.slide);
  const lines = slide.elements.flatMap((e) => e.kind?.text?.paragraphs ?? []).map((p) => p.runs.map((r) => r.text).join(""));
  await page.setContent(`<body style="margin:0;background:#000">${slideSvg(lines, "#2F5FB8", 640, 360)}</body>`);
  const jpeg = await capture(page, { type: "jpeg", quality: 85 });
  await page.close();
  return jpeg;
}

async function settle(page, ms = 600) {
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.evaluate(() => document.fonts.ready);
  await sleep(ms);
}

const NOTICES = [
  { type: "notice", level: "warning", message: "3 media files are missing in “Wide Open Fields”", key: "missingMedia:a" },
  { type: "notice", level: "error", message: "Couldn't clear the props: the server is restarting", key: "props" },
  { type: "notice", level: "warning", message: "The font “Harbor Sans” isn't installed on the server; another font is used", key: "fonts" },
  { type: "notice", level: "error", message: "Output “Lobby” stopped: the receiver is gone", key: "output:lobby" },
  { type: "notice", level: "info", message: "Timer “Countdown” reset", key: "timer" },
];

const stub = await startStub({ dist: join(ROOT, "dist"), previewJpeg: await makePreviewJpeg() });
const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
const page = await context.newPage();
watch(page);
page.on("console", (m) => {
  if (m.type() === "error" && !/WebSocket|ERR_EMPTY_RESPONSE|ERR_CONNECTION|501|404|423/.test(m.text())) console.error(`[${w}] console: ${m.text()}`);
});
page.on("pageerror", (e) => console.error(`[${w}] page error: ${e.message}\n${e.stack}`));
const esc = async () => {
  await page.keyboard.press("Escape");
  await settle(page, 250);
};

/** The Show page with the playlist open and a presentation selected: header and status bar. */
async function openShow() {
  stub.setMode("local");
  await page.goto(stub.url + "/");
  await settle(page, 1000);
  await step("open the playlist", async () => {
    const playlists = page.getByRole("list", { name: "Playlists" });
    if (!(await playlists.getByText("Sunday Morning").isVisible().catch(() => false))) await playlists.getByText("Sundays").click();
    await playlists.getByText("Sunday Morning").click();
    await page.getByRole("list", { name: "Playlist items" }).getByText("Morning Lantern").click();
  });
  await page.mouse.move(w - 5, h - 5);
  await settle(page, 1500);
}

/** The screens around the pages: connect, the menu, the pill, "?", toasts, offline, removed. */
async function start() {
  // Connect screen: no server answering, then a server that wants pairing.
  stub.setMode("down");
  await page.goto(stub.url + "/");
  await settle(page);
  await shot(page, "connect");
  stub.setMode("unpaired");
  await page.goto(stub.url + "/");
  await settle(page);
  await shot(page, "connect-pair");

  await openShow();
  await shot(page, "show");

  // The Oriel menu, every pane.
  await step("Oriel menu", async () => {
    await page.locator(".oriel .logo").click();
    await settle(page, 200);
    const panes = ["file", "edit", "view", "import", "export", "settings", "reports", "help"];
    for (let i = 0; i < panes.length; i++) {
      await page.locator(`[data-cat="${i}"]`).hover();
      await settle(page, 150);
      await shot(page, `menu-${panes[i]}`);
    }
  });
  await esc();
  await page.mouse.move(w - 5, h - 5);

  // Connection pill, "?".
  await step("connection pill", async () => {
    await page.locator(".conn .pill").click();
    await settle(page, 400);
    await shot(page, "connection");
  });
  await esc();
  await step("shortcut list", async () => {
    await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
    await settle(page, 300);
    await shot(page, "shortcuts");
  });
  await esc();

  // Toasts: five notices, three lines on screen (two toasts and "3 more").
  for (const n of NOTICES) stub.push(n);
  await settle(page, 300);
  await shot(page, "toasts");
  await page.reload();
  await settle(page, 1200);

  // The site isn't set up yet: a line says where to finish it.
  await step("site not set up", async () => {
    const ctl = (body) => fetch(`${stub.url}/api/v1/__stub/site`, { method: "POST", body: JSON.stringify(body) });
    await ctl({ setup: { setUp: false, youHold: true, holder: { name: "Booth PC" } } });
    await page.getByTestId("site-not-set-up").waitFor({ timeout: 8000 });
    await settle(page, 300);
    await shot(page, "site-not-set-up");
    await ctl({ reset: true });
  });

  // The screens turned off on this server: a line says where to turn them on; it goes by itself.
  await step("screens turned off", async () => {
    const ctl = (body) => fetch(`${stub.url}/api/v1/__stub/services`, { method: "POST", body: JSON.stringify(body) });
    await ctl({ set: { id: "screens", enabled: false, state: "off", uses: [] } });
    await page.getByTestId("screens-off").waitFor({ timeout: 8000 });
    await settle(page, 300);
    await shot(page, "screens-off");
    await ctl({ set: { id: "screens", enabled: true, state: "running" } });
    await page.getByTestId("screens-off").waitFor({ state: "detached", timeout: 8000 });
    await ctl({ reset: true });
  });

  // Offline: the stub drops the socket and refuses reconnects.
  stub.setMode("down");
  await sleep(2500);
  await shot(page, "offline");

  // Back online: the green banner for 3.5 s.
  stub.setMode("local");
  await page.getByRole("button", { name: "Retry now" }).click({ timeout: 2000 }).catch(() => {});
  await sleep(1200);
  await shot(page, "reconnected");
  await sleep(3000);

  // The site removes this computer: the socket closes with 4003, back to the connect screen.
  stub.revoke();
  await settle(page, 800);
  await shot(page, "revoked");
  stub.setMode("local");
}

if (name === "start") await start();
else {
  await openShow();
  // Edit and Reflow (modes) and every page: scripts/shots/<page>.mjs.
  const ctx = {
    page,
    w,
    h,
    stub,
    shot: (n) => shot(page, n),
    // Another tab's shot (a page's own tab, e.g. with a stand-in for the desktop shell).
    shotOf: (p, n) => shot(p, n),
    settle: (ms) => settle(page, ms),
    esc,
    step,
    async openPage(label) {
      await page.getByRole("navigation", { name: "Pages" }).getByRole("button", { name: label }).click();
      await settle(page, 900);
      await page.mouse.move(w - 5, h - 5);
    },
  };
  const { default: run } = await import(pathToFileURL(join(ROOT, "scripts/shots", `${name}.mjs`)).href);
  await step(`page ${name}`, () => run(ctx));
}

await context.close();
await browser.close();
await stub.close();
await finish();
