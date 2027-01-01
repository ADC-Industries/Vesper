// Screenshots of the Vesper Launcher's screens for design reviews: the setup (every step and
// state), the window, and the tray icon's flyout. The page is Oriel's web build's Launcher
// entry (apps/oriel/dist/launcher.html: `npm run build` there first), served as the Launcher
// serves it, with a stand-in for the Launcher's local API (synthetic data only), so no service
// or network is needed.
//
//   node apps/launcher-tray/shots.mjs [<output folder>]
//
// Uses Oriel's Playwright (`npm ci` at the repository's root first) and the same headless Chromium
// (ORIEL_CHROMIUM overrides it). The PNGs are never committed.

import { spawn } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "../../node_modules/playwright-core/index.mjs";
import { stubServices } from "../oriel/test/stub/routes/services.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const UI = join(ROOT, "apps/oriel/dist");
const OUT = resolve(process.argv[2] ?? join(tmpdir(), "launcher-shots"));
const CHROMIUM =
  process.env.ORIEL_CHROMIUM ??
  join(homedir(), ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell");
const BASE = "http://127.0.0.1:5556";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });

// ---------- the stand-in API's state ----------
const MB = 1 << 20;
const PRODUCTS = [
  ["oriel", "vesper-oriel", "Oriel", "The control app volunteers use during services", 310],
  ["site-manager", "vesper-site-manager", "Site Manager", "Looks after the site: PCs, machines, backups and updates", 120],
  ["transept", "vesper-transept", "Transept", "The livestream switcher: cameras, scenes and the stream", 320],
  ["cantor", "vesper-cantor", "Cantor | Live", "The sound desk: channels, buses, monitors and the stream mix", 300],
  ["server", "vesper", "Vesper server", "Sends slides, lyrics and media to your screens", 540],
  ["codex", "", "Codex", "The library: songs, media, themes and settings", 0],
  ["display", "vesper-mosaic-display", "Mosaic", "Shows the screens your site sends to this box", 180],
];
const ROLE_DEFS = [
  ["both", "Both on this PC", "The server and Oriel together. For a church running everything from one computer.", ["oriel", "site-manager", "server"]],
  ["operator", "Operator station", "Volunteers run services here with Oriel. The server is another PC.", ["oriel"]],
  ["server", "Server", "Sends the slides and video to your screens. Can live in a rack or closet with no one at it.", ["site-manager", "server"]],
  ["display", "Display box", "A small PC behind a TV or projector that shows what the site sends it.", ["display"]],
];
const SITE = { name: "BOOTH-SERVER", site: "Example Church", url: "http://192.0.2.10:5555", host: "192.0.2.10", version: "0.2.0" };
// (An older server, or one in another server's site, advertises no site name: listed by its host.)
const SITE2 = { name: "HALL-SERVER", site: null, url: "http://192.0.2.30:5555", host: "hall-server.local", version: "0.2.0" };
const JOINED = { state: "joined", server: SITE.url, serverName: SITE.site, keyId: "k1", joinedAt: "2026-11-29T10:00:00Z" };
// Times relative to now (the window says "2 h ago").
const before = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
// The site's server checking GitHub, as its report answer says.
const SITE_GITHUB = () => ({ enabled: true, lastCheck: before(125), intervalHours: 6 });

// Vesper Camera (`GET /camera`): what the site sends, and how the camera stands.
const PICTURES = [
  { id: "1", name: "Main screen", source: "BOOTH-SERVER (Vesper Main)" },
  { id: "2", name: "Lower thirds", source: "BOOTH-SERVER (Vesper Lower thirds)" },
  { id: "transept", name: "Transept", source: "BOOTH-SERVER (Transept)" },
];
const camera = (over = {}) => ({ name: "Vesper Camera", on: false, picture: null, pictures: PICTURES, state: "off", retry: false, keep: false, ...over });

let S;
// `noDisplay`: a PC where the Launcher can't set up a display box (no Mosaic package).
function fresh({ linux = false, noDisplay = false, noDesktop = false } = {}) {
  S = {
    linux, noDisplay, noDesktop, role: null, roleChosen: false, firstRun: true, installed: {}, products: {}, site: { mode: "new" }, library: null,
    sites: [SITE], join: { state: "notJoined" }, run: { state: "idle", target: [], products: [], steps: [], notes: [], at: null },
    available: {}, channel: { server: null, lastReport: null, problem: null }, product: {}, dead: false,
    name: null, settings: { autoRestart: true, updates: "ask", trayAtLogin: true }, lastCheck: null, camera: camera(),
  };
}
const platform = () => (S.linux ? "linux-x86_64" : "windows-x86_64");
const NAMES = Object.fromEntries(ROLE_DEFS.map((r) => [r[0], r[1]]));
// A server without a desktop gets no Site Manager by itself.
const roleDefs = () => (S.noDesktop ? ROLE_DEFS.map(([id, n, d, p]) => [id, n, d, p.filter((k) => k !== "site-manager")]) : ROLE_DEFS);
function machine() {
  return {
    platform: platform(), role: S.role, roleChosen: S.roleChosen,
    roles: roleDefs().map(([id, name, description, products]) => {
      const available = id !== "display" || !S.noDisplay;
      return { id, name, description, available, note: available ? "Installs " + products.map((k) => PRODUCTS.find((p) => p[0] === k)[2]).join(" and ") + " by default" : "Not available on this kind of PC yet.", products };
    }),
    products: PRODUCTS.map(([key, product, name, what]) => {
      const def = roleDefs().find((r) => r[0] === S.role)?.[3] ?? [];
      const available = key !== "display" || !S.noDisplay;
      return { key, ...(product ? { product } : {}), name, what, wanted: S.products[key] ?? def.includes(key), default: def.includes(key), installed: !!S.installed[key], ...(S.installed[key] ? { version: "0.2.0" } : {}), available, ...(available ? {} : { note: "Not available on this kind of PC yet." }) };
    }),
    site: S.site, library: S.library, source: "auto", join: S.join, run: S.run,
    ...(S.idnSites ? { idnSites: S.idnSites } : {}),
    desktop: !S.noDesktop, ...(S.installed.server ? { adminUrl: "http://booth-server:5555/admin/" } : {}),
  };
}
function statusProducts() {
  const v = [];
  for (const [key, product, name] of PRODUCTS) {
    if (!product || !S.installed[key]) continue;
    // (Oriel is an app the Launcher installs but doesn't run: `installed`.)
    v.push({ product, name, version: "0.2.0", state: ["vesper-oriel", "vesper-site-manager", "vesper-transept", "vesper-cantor"].includes(product) ? "installed" : "running", restarts: 0, ...S.product[product] });
  }
  v.push({ product: "vesper-launcher", name: "Vesper Launcher", version: "0.2.0", state: "running", restarts: 0, ...S.product["vesper-launcher"] });
  return v;
}
function overview() {
  return {
    status: { machineId: "4f1c2a9e-0000-4000-8000-000000000001", machineName: "Booth PC", launcherVersion: "0.2.0", platform: platform(), roles: [], products: statusProducts(),
      health: { cpus: 8, cpuPercent: 9, memoryTotal: 16e9, memoryAvailable: 9.4e9, diskTotal: 512e9, diskFree: 318e9, gpus: [] } },
    available: S.available, kinds: { "vesper-oriel": "package", "vesper-site-manager": "package", "vesper-transept": "package", "vesper-cantor": "package", vesper: "nsis", "vesper-mosaic-display": "nsis", "vesper-launcher": "self" },
    hasLog: { "vesper-oriel": false, "vesper-site-manager": false, "vesper-transept": false, "vesper-cantor": false, vesper: true, "vesper-mosaic-display": true, "vesper-launcher": true },
    // The site's "Local control of updates"; the installed apps' programs (the tray app opens them); how the last Open went.
    localUpdates: S.local ?? true,
    programs: Object.fromEntries(
      [["oriel", "vesper-oriel", "Vesper Oriel"], ["site-manager", "vesper-site-manager", "Vesper Site Manager"], ["transept", "vesper-transept", "Vesper Transept"], ["cantor", "vesper-cantor", "Vesper Cantor"]]
        .filter(([k]) => S.installed[k])
        .map(([, product, folder]) => [product, S.linux ? `/usr/bin/${product}` : `C:\\Program Files\\${folder}\\${product}.exe`]),
    ),
    opened: S.opened ?? {},
    channel: S.channel,
    ...(S.link ? { link: S.link } : {}),
    setup: { firstRun: S.firstRun, roles: [], availableRoles: [], join: S.join, roleStatus: { applied: [] }, machineName: S.name ?? "BOOTH-PC", defaultMachineName: "BOOTH-PC", machineId: "4f1c2a9e-0000-4000-8000-000000000001", role: S.role, runState: S.run.state },
    github: S.github ?? { direct: false, status: {} }, run: S.run, light: "ok", settings: S.settings, lastCheck: S.lastCheck, siteHere: S.siteHere ?? null,
    releaseChannel: S.settings.releaseChannel ? { channel: S.settings.releaseChannel, from: "settings" } : { channel: "stable", from: "config" },
  };
}
function review(c) {
  const want = {}, have = S.installed;
  const def = roleDefs().find((r) => r[0] === c.role)[3];
  for (const [k] of PRODUCTS) want[k] = c.products?.[k] ?? (k === "codex" ? def.includes("server") && (c.site?.library ?? "here") === "here" : def.includes(k));
  const r = { role: c.role, roleName: NAMES[c.role], wanted: want, kept: [], installed: [], removed: [], warnings: [], needsConfirm: false };
  for (const [k, , name, what, size] of PRODUCTS) {
    if (have[k] && want[k]) r.kept.push({ key: k, name, detail: "Stays installed and keeps its settings." });
    else if (!have[k] && want[k]) r.installed.push(k === "codex" ? { key: k, name, detail: "Keeps the site's library on this PC." } : { key: k, name, detail: `${what}. ${size} MB to download.`, sizeBytes: size * MB });
    else if (have[k] && !want[k]) r.removed.push({ key: k, name, detail: k === "server" ? "Stopped, then uninstalled. A backup of its library and settings stays on this PC; the media files aren't in the backup: they stay in its data folder." : k === "oriel" ? "Stopped, then uninstalled. Your songs and playlists live on the server, so nothing is lost." : k === "codex" ? "The library is no longer kept on this PC. A backup of it stays here (without the media files: they stay in the server's data folder)." : "Stopped, then uninstalled." });
  }
  if (S.join.state === "joined") r.kept.push({ key: "place", name: "This PC's place in Example Church", detail: "It stays joined under the same name. No new approval is needed." });
  if (r.removed.some((x) => x.key === "server")) { r.needsConfirm = true; r.warnings.push("The Vesper server leaves this PC. Screens it runs go dark, and Oriel on other PCs has to use another server of the site. A backup of its library and settings stays on this PC; the media files aren't in the backup: they stay in its data folder."); }
  const adds = r.installed.filter((x) => x.sizeBytes);
  if (adds.length) r.downloadBytes = adds.reduce((n, x) => n + x.sizeBytes, 0);
  r.nothing = !r.installed.length && !r.removed.length;
  return r;
}
// An app the server goes without ("Install now"), as the Launcher says it.
const missingApp = (key, note) => {
  const [, product, name, what] = PRODUCTS.find((p) => p[0] === key);
  return { key, product, name, what, note, installing: false };
};
const LATER = "The server runs without it, and the Launcher installs it by itself at night, between 2:00 and 3:00, once it can be had. To have it sooner, install it now.";
const MANAGER_NOTE = `Site Manager isn't installed yet: no package of it for this PC was found on your church's server or on the internet. ${LATER} Until then its pages are at http://booth-server:5555/admin/ in a web browser.`;
let runAt = 0;
const progress = (key, phase, percent, extra = {}) => ({ key, name: PRODUCTS.find((p) => p[0] === key)[2], action: "install", phase, received: 0, percent, attempt: 1, ...extra });
function setRun(state, products) { S.run = { state, target: [], products, steps: [], notes: [], at: "2026-11-29T10:00:" + String(++runAt).padStart(2, "0") + "Z" }; }

const doctor = {
  ranAt: "2026-11-29T10:05:00Z", launcher: [["Launcher", "0.2.0"], ["Platform", "windows-x86_64"], ["Site", "Example Church (192.0.2.10)"], ["Last report", "a few seconds ago"]], report: "(report)",
  doctor: { ran: true, level: "warning", headline: "1 thing is worth fixing", problems: 0, warnings: 1, durationMs: 4100, problem: null, facts: {},
    groups: [
      { id: "network", title: "Network", status: "ok", about: "Connected by cable at full speed.", checks: [{ id: "n", title: "Network interface", status: "ok", explanation: "Wired, 1000 Mbit/s, 192.0.2.31." }] },
      { id: "shared", title: "Phones, TVs and speakers", status: "warning", about: "Other devices on this network can slow video down.", checks: [{ id: "s", title: "Devices", status: "warning", explanation: "14 devices announce themselves on this network (TVs, speakers).", fix: "Put the AV equipment on its own network or VLAN." }] },
      { id: "firewall", title: "Firewall", status: "ok", about: "Nothing is blocking Vesper.", checks: [{ id: "f", title: "Firewall", status: "ok", explanation: "Vesper is allowed through." }] },
    ] },
};

async function api(route) {
  const req = route.request();
  const u = new URL(req.url());
  const path = u.pathname;
  const json = (body, status = 200) => route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
  // As the Launcher serves its window: launcher.html at / and /tray, the build's assets/.
  if (path === "/" || path === "/tray") return route.fulfill({ contentType: "text/html", body: readFileSync(join(UI, "launcher.html")) });
  if (path.startsWith("/assets/")) {
    const types = { js: "text/javascript", css: "text/css", woff2: "font/woff2", svg: "image/svg+xml" };
    return route.fulfill({ contentType: types[path.split(".").pop()] ?? "application/octet-stream", body: readFileSync(join(UI, path)) });
  }
  if (path.startsWith("/tray/do/")) {
    // (The tray app acts on these; Open is noted as the tray app would say it went.)
    if (path === "/tray/do/launch") S.launched = u.searchParams.get("p");
    if (path === "/tray/do/close-app") S.closeApp = u.searchParams.get("p");
    return route.fulfill({ status: 204 });
  }
  if (S.dead) return route.abort();
  const p = path.replace("/launcher/v1", "");
  const m = req.method();
  if (p === "/overview") return json(overview());
  if (p === "/machine" && m === "GET") return json(machine());
  if (p === "/sites") { await sleep(300); return json(S.sites); }
  if (p === "/machine/review") return json(review(req.postDataJSON()));
  if (p === "/machine" && m === "PUT") {
    const c = req.postDataJSON();
    const r = review(c);
    // As the Launcher answers: removing the server takes the person's word.
    if (r.needsConfirm && !c.confirm) return json({ error: { code: "confirm", message: "this removes the Vesper server from this PC: " + r.warnings.join(" ") + ' Send it again with "confirm": true' } }, 409);
    S.role = c.role; S.roleChosen = true; S.products = c.products ?? {}; S.lastPut = c;
    setRun("applying", [...r.installed.filter((x) => x.sizeBytes).map((x, i) => progress(x.key, i ? "waiting" : "downloading", i ? 0 : 12)), ...r.removed.map((x) => ({ ...progress(x.key, "waiting", 0), action: "remove" }))]);
    return json(machine());
  }
  if (p === "/machine/run/retry" || p === "/machine/run/cancel") return json(S.run);
  if (p.endsWith("/install-now") && m === "POST") {
    if (S.serviceOn && !req.postDataJSON().confirm) return json({ error: { code: "confirm", message: "a service or a recording is on at the server on this PC" } }, 409);
    const x = S.run.missing.find((a) => p === `/products/${a.product}/install-now`);
    x.installing = true;
    S.run.products = [...S.run.products.filter((a) => a.key !== x.key), progress(x.key, "waiting", 0)];
    return json(S.run, 202);
  }
  if (p === "/setup/join" && m === "POST") {
    const b = req.postDataJSON();
    if (!b.onTv) S.join = b.code ? JOINED : { state: "waiting", server: SITE.url, serverName: SITE.site, expiresInSeconds: 540, checkCode: "305718" };
    return json(overview().setup);
  }
  if (p === "/setup/join" && m === "DELETE") { S.join = { state: "notJoined" }; return json(overview().setup); }
  if (p === "/setup" && m === "PUT") { const b = req.postDataJSON(); if ("machineName" in b) S.name = b.machineName; return json(overview().setup); }
  if (p === "/setup") return json(overview().setup);
  if (p === "/camera" && m === "PUT") {
    const c = req.postDataJSON();
    const picture = PICTURES.find((x) => x.id === c.picture) ?? S.camera.picture ?? PICTURES[0];
    const on = c.on ?? S.camera.on;
    S.camera = camera({ on, picture, state: on ? "starting" : "off" });
    return json(S.camera);
  }
  if (p === "/camera") return json(S.camera);
  if (p === "/settings" && m === "PUT") { Object.assign(S.settings, req.postDataJSON()); return json(S.settings); }
  if (p === "/settings") return json(S.settings);
  if (p === "/check") {
    if (S.lastCheck?.n) return json({ error: { code: "tooSoon", message: "Checked less than a minute ago: try again in 52 seconds." }, last: S.lastCheck }, 429);
    S.lastCheck = { at: "2026-11-29T10:42:00Z", source: "site", found: S.available, n: 1 };
    return json(S.lastCheck);
  }
  if (p === "/pairing-code") return json({ code: "482913", expiresInSeconds: 597 });
  if (p === "/site-join-code" && m === "POST") {
    if (S.siteCodeRefused) return json({ error: { code: "conflict", message: "the server on this PC gave no site join code (401): this request needs a key" } }, 409);
    return json({ id: 4, code: "716 254", expiresAt: "2026-11-29T10:10:00Z", expiresInSeconds: 600, triesLeft: 5, issuer: "server machine" }, 201);
  }
  if (p === "/services" || p.startsWith("/services/")) {
    // The server on this PC, passed on: a change takes the site's admin password.
    if (S.serverDown) return json({ error: { code: "unavailable", message: "the server on this PC doesn't answer" } }, 503);
    const answer = () => json({ server: "Booth PC", reachable: true, at: new Date().toISOString(), services: S.services });
    if (m === "GET") return answer();
    const b = req.postDataJSON();
    const s = S.services.find((x) => x.id === p.split("/")[2]);
    if (b.password !== "blue lantern") return json({ error: { code: "forbidden", message: "the site's admin password is wrong or missing" } }, 403);
    if (s.uses.length && !b.confirm && !b.enabled) return json({ error: { code: "liveShow", message: `${s.name} is in use`, live: s.uses.map((u) => u.text) } }, 409);
    if (p === "/services/core/restart") {
      // Answers first, then is away for a few seconds.
      setTimeout(() => (S.serverDown = true), 300);
      setTimeout(() => (S.serverDown = false), 5000);
    }
    if (m === "PUT") Object.assign(s, { enabled: b.enabled, state: b.enabled ? "running" : "off", uses: [] });
    return answer();
  }
  if (p === "/diagnostics") return json(doctor);
  if (p === "/catalogue") return json({ products: PRODUCTS.filter(([k, product]) => product && !S.installed[k]).map(([, product, name]) => ({ product, name, stable: "0.2.0" })) });
  if (/\/logs$/.test(p)) return route.fulfill({ contentType: "text/plain", body: ["Vesper 0.2.0 starting", "listening on 0.0.0.0:5555", "output 1 on display 2"].map((l, i) => `2026-11-29T09:0${i}:00Z  INFO ${l}`).join("\n") });
  if (/\/start$|\/stop$/.test(p)) return route.fulfill({ status: 204 });
  if (/^\/products\/[^/]+\/waiting$/.test(p) && m === "POST") {
    // An app's update waiting until it is closed: Later or Close and update.
    const w = S.product[p.split("/")[2]]?.waiting;
    if (!w) return json({ error: { code: "conflict", message: "no update waits for it to close" } }, 409);
    const a = req.postDataJSON().answer;
    if (a === "later") w.later = true;
    if (a === "closeAndUpdate") Object.assign(w, { closing: true, later: false });
    return json(w);
  }
  return json({ error: { code: "notFound", message: "no such route" } }, 404);
}

// ---------- taking them ----------
// Five parts side by side, each its own process with its own stand-in; LAUNCHER_SHOTS_ONLY=<part>
// takes one alone.
const PARTS = ["home", "setup", "window", "services", "others"];
const only = process.env.LAUNCHER_SHOTS_ONLY;
if (only && !PARTS.includes(only)) throw new Error(`LAUNCHER_SHOTS_ONLY is one of ${PARTS.join(", ")}`);
if (!only) {
  const runs = PARTS.map((part) => new Promise((done) => spawn(process.execPath, [fileURLToPath(import.meta.url), OUT], { stdio: "inherit", env: { ...process.env, LAUNCHER_SHOTS_ONLY: part } }).on("close", (code) => done(code ? [part] : []))));
  const failed = (await Promise.all(runs)).flat();
  if (failed.length) console.error("shots: these parts failed:", failed.join(", "));
  process.exit(failed.length ? 1 : 0);
}
const browser = await chromium.launch({ executablePath: CHROMIUM });
const ctx = await browser.newContext({ viewport: { width: 760, height: 560 } });
await ctx.route(BASE + "/**", api);
const page = await ctx.newPage();
page.on("console", (m) => m.type() === "error" && !/Failed to load resource/.test(m.text()) && console.error("console:", m.text()));
page.on("pageerror", (e) => console.error("page error:", e.message));
const shot = async (name, p = page) => {
  await sleep(350);
  const file = join(OUT, `launcher-${name}.png`);
  await p.screenshot({ path: file });
  console.log(file);
};
const click = (sel) => page.click(sel);
const next = () => click(".wz-foot .btn.pri");
const tick = () => sleep(2300); // the page asks the API every two seconds
// The setup from the start, with `prep` setting the stand-in up first.
const open = async (opts, prep) => {
  fresh(opts);
  prep?.();
  await page.goto(BASE + "/");
  await page.waitForSelector(".role");
  await sleep(600);
};

/** The window's pages behind home's gear (Programs first). */
const programs = async () => {
  await page.waitForSelector('[data-act="gear"]');
  await click('[data-act="gear"]');
  await page.waitForSelector(".prod");
};

/** Back to home from the pages behind the gear: what is wrong or waits for someone stands there. */
const goHome = async () => {
  await click('[data-act="home-back"]');
  await page.waitForSelector('[data-act="gear"]');
};

/** Vesper Camera on Home, in every state, in the usual window and a narrow one. */
async function cameraShots() {
  const on = { on: true, picture: PICTURES[0] };
  const NOTHING = "Your site sends no picture over the network yet. In Oriel, open Configure Screens, choose a screen and use Add output with IDN Open Protocol. Transept's picture shows up here too while Transept is on.";
  const states = {
    off: [camera(), "Off. Turn it on"],
    ready: [camera({ ...on, state: "ready" }), "Ready. Choose Vesper Camera"],
    nothing: [camera({ pictures: [], empty: NOTHING }), "sends no picture"],
    "not-sent": [camera({ ...on, pictures: PICTURES.slice(1), state: "problem", problem: "Main screen isn't being sent right now, so the camera is black." }), "isn't being sent"],
    "old-windows": [camera({ unsupported: "Vesper Camera needs Windows 11. This PC has an older Windows." }), "needs Windows 11"],
    "setting-up": [camera({ ...on, state: "settingUp" }), "Setting up"],
    "secure-boot": [camera({ ...on, state: "problem", retry: true, detail: "modprobe: ERROR: could not insert 'v4l2loopback': Key was rejected by service", problem: 'Secure Boot on this PC blocks the camera\'s driver. To allow it once: open a terminal, type "sudo mokutil --import /var/lib/shim-signed/mok/MOK.der" and choose a password. Restart the PC, pick "Enroll MOK" on the blue screen and type that password. Then try again here.' }), "Secure Boot"],
    stopped: [camera({ ...on, state: "problem", problem: "The camera stopped. It is started again by itself.", detail: "no picture from BOOTH-SERVER (Vesper Main)\n(ended: exit code: 1)" }), "The camera stopped"],
  };
  for (const [name, [view, words]] of Object.entries(states)) {
    S.camera = view;
    await tick();
    if (!(await page.textContent('[data-testid="camera-line"]')).includes(words)) console.error(`the camera's line doesn't say "${words}"`);
    if (name === "stopped") await click('[data-testid="camera"] summary');
    const show = () => page.locator('[data-testid="camera"]').evaluate((e) => e.scrollIntoView({ block: "center" }));
    await show();
    await shot(`home-14-camera-${name}`);
    await page.setViewportSize({ width: 440, height: 640 });
    await show();
    await shot(`home-14-camera-${name}-440`);
    await page.setViewportSize({ width: 800, height: 600 });
  }
  // The switch and the list send what was chosen.
  S.camera = camera();
  await tick();
  await click('[data-act="camera-switch"]');
  await sleep(300);
  await page.selectOption('[data-act="camera-picture"]', "transept");
  await sleep(300);
  if (!S.camera.on || S.camera.picture.id !== "transept") console.error("the camera's switch or list didn't reach the Launcher:", JSON.stringify(S.camera));
}

/** Home: open and closed apps, one not installed, an update; one installing while the server has
 *  crashed; the smallest window; a box behind a TV. */
async function homeShots() {
  fresh();
  Object.assign(S, { role: "both", roleChosen: true, firstRun: false, installed: { oriel: true, "site-manager": true, transept: true, server: true, codex: true }, site: { mode: "new", name: "Example Church" }, library: "here",
    join: JOINED, available: { "vesper-oriel": "0.2.1" }, channel: { server: SITE.url, lastReport: before(0.5), problem: null, lastReached: before(0.5), github: SITE_GITHUB() } });
  setRun("done", []);
  await page.setViewportSize({ width: 800, height: 600 });
  await page.goto(BASE + "/?in=tray");
  await page.waitForSelector('[data-testid="home-apps"]');
  await page.evaluate(() => dispatchEvent(new CustomEvent("vesper-open-apps", { detail: ["vesper-oriel"] })));
  await shot("home-1");
  await click('[data-act="home-update"]');
  await shot("home-2-update-ask");
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("home-3-440");
  await page.setViewportSize({ width: 800, height: 600 });
  await click('[data-act="home"][data-key="cantor"]');
  await sleep(300);
  if (S.lastPut?.products?.cantor !== true) console.error("Install didn't ask for Cantor:", JSON.stringify(S.lastPut));
  S.run.products = [progress("cantor", "downloading", 46)];
  S.available = {};
  S.product.vesper = { state: "failed", restarts: 3 };
  await tick();
  await shot("home-4-installing-server-crashed");
  await click('[data-act="gear"]');
  await page.waitForSelector(".prod");
  await shot("home-5-behind-the-gear");
  setRun("done", []);
  S.product = { "vesper-oriel": { version: "0.2.0" }, "vesper-site-manager": { version: "0.2.1", previous: "0.2.0", lastUpdate: { from: "0.2.0", to: "0.2.1", result: "installed", at: before(60) } } };
  S.available = { "vesper-oriel": "0.2.1", vesper: "0.2.1" };
  await tick();
  await shot("home-7-programs");
  await click('[data-product="vesper-oriel"] [data-act="update-ask"]');
  await shot("home-8-programs-update-ask");
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("home-9-programs-440");
  await page.setViewportSize({ width: 800, height: 600 });
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  await shot("home-10-this-pc");
  await click('[data-act="pc-name-edit"]');
  await page.fill("#pcNameEdit", "Sound booth");
  await shot("home-11-rename");
  await page.keyboard.press("Enter");
  await tick();
  if (!(await page.textContent('[data-act="pc-name-edit"]')).includes("Sound booth")) console.error("the new name isn't in the header");
  await click('[data-act="home-back"]');
  await cameraShots();
  // The PC's link to its site: not up yet, then paired before the link existed.
  const LINK = { proxy: "http://127.0.0.1:5559", enrolled: true, connected: false, pairAgain: false, site: "Example Church" };
  for (const [name, link, words] of [
    ["connecting", { ...LINK, error: "The server at 192.0.2.10 doesn't answer." }, "Connecting to Example Church…"],
    ["pair-again", { ...LINK, proxy: null, enrolled: false, pairAgain: true }, "Pair this PC again"],
  ]) {
    S.link = link;
    await tick();
    if (!(await page.textContent(".pc .where")).includes(words)) console.error(`home doesn't say "${words}"`);
    await shot(`home-12-${name}`);
    await page.setViewportSize({ width: 440, height: 640 });
    await shot(`home-12-${name}-440`);
    await page.setViewportSize({ width: 800, height: 600 });
    await programs();
    await shot(`home-13-${name}-behind-the-gear`);
    await goHome();
  }
  fresh({ linux: true });
  Object.assign(S, { role: "display", roleChosen: true, firstRun: false, installed: { display: true }, join: JOINED, channel: { server: SITE.url, lastReport: before(0.5), problem: null } });
  setRun("done", []);
  await page.goto(BASE + "/?in=tray");
  await page.waitForSelector('[data-act="gear"]');
  await sleep(500);
  await shot("home-6-display-box");
}

try {
  if (only === "home") await homeShots();
  if (only === "setup") await setupShots();
  if (only === "window") await windowShots();
  if (only === "services") await servicesShots();
  if (only === "others") await otherShots();
} finally {
  await browser.close();
}

/** Behind the gear, Services: this PC's server; one in use turned off (both steps, the password,
 *  wrong first), then on without a question and without the password again; Restart; a server
 *  that doesn't answer; the smallest window; no tab on a PC without the server. */
async function servicesShots() {
  const expect = (ok, what) => ok || console.error("shots: services:", what);
  const line = (id) => `li[data-service="${id}"]`;
  const flip = (id) => click(`${line(id)} [data-act="service-switch"]`);
  const isOn = (id) => page.getAttribute(`${line(id)} [data-act="service-switch"]`, "aria-checked");
  fresh();
  Object.assign(S, { role: "both", roleChosen: true, firstRun: false, installed: { oriel: true, "site-manager": true, server: true, codex: true }, site: { mode: "new", name: "Example Church" }, library: "here", join: JOINED, services: stubServices() });
  setRun("done", []);
  await page.setViewportSize({ width: 800, height: 600 });
  await page.goto(BASE + "/");
  await programs();
  await click('[data-act="tab"][data-v="services"]');
  await page.waitForSelector(line("core"));
  await shot("80-services");
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("80b-services-440");
  await page.setViewportSize({ width: 800, height: 600 });
  await flip("cantor");
  await page.waitForSelector('[data-step="inUse"]');
  await shot("81-services-in-use");
  expect((await page.evaluate(() => document.activeElement?.textContent)) === "Cancel", "Cancel hasn't the focus");
  await click('[data-act="service-yes"]');
  await page.waitForSelector('[data-step="last"]');
  await shot("82-services-last");
  await click('[data-act="service-yes"]');
  await page.waitForSelector('[data-testid="service-password"]');
  await shot("83-services-password");
  await page.keyboard.type("blue lamp");
  await page.keyboard.press("Enter");
  await page.waitForSelector('[data-testid="service-password"] [role="alert"]');
  await shot("84-services-password-wrong");
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("84b-services-password-440");
  await page.setViewportSize({ width: 800, height: 600 });
  await page.keyboard.type("blue lantern");
  await page.keyboard.press("Enter");
  await page.waitForSelector(".scrim", { state: "detached" });
  await sleep(300);
  expect((await isOn("cantor")) === "false", "Cantor is still on");
  await shot("85-services-off");
  await flip("transept");
  await sleep(400);
  expect((await isOn("transept")) === "true" && !(await page.$(".scrim")), "turning on asked something, or didn't happen");
  await click(`${line("transept")} [data-act="service-restart"]`);
  await page.waitForSelector('[data-step="free"]');
  await shot("86-services-restart-free");
  await page.keyboard.press("Escape");
  await page.waitForSelector(".scrim", { state: "detached" });
  await click(`${line("core")} [data-act="service-restart"]`);
  await click('[data-act="service-yes"]');
  await page.waitForSelector('[data-testid="services-restarting"]');
  await sleep(3500);
  expect(!(await page.$('[data-testid="services-silent"], [role="alert"]')), "an error while Core restarts");
  await shot("86b-services-core-restarting");
  await page.waitForSelector('[data-testid="services-restarting"]', { state: "detached" });
  expect(!(await page.isDisabled(`${line("screens")} [data-act="service-switch"]`)), "the switches stay grey after Core's restart");
  Object.assign(S.services[1], { enabled: true, state: "down", restarts: 2, problem: "The sound card “Example Audio 32” isn't connected" });
  await sleep(3300);
  await shot("87-services-crashed");
  S.serverDown = true;
  await page.waitForSelector('[data-testid="services-silent"]');
  expect(await page.isDisabled(`${line("screens")} [data-act="service-switch"]`), "a silent server can be switched");
  await shot("88-services-silent");
  await page.goto(BASE + "/");
  await programs();
  await click('[data-act="tab"][data-v="services"]');
  await page.waitForSelector('[data-testid="services-silent"]');
  await shot("89-services-silent-from-start");
  S.installed = { oriel: true };
  S.role = "operator";
  await tick();
  expect(!(await page.$('[data-act="tab"][data-v="services"]')), "a PC without the server has the tab");
}

async function setupShots() {
  // ---- The setup, Windows, one site on the network ----
  // Step 1: a server found, so "On another computer" is suggested; each answer.
  await open();
  await shot("01-setup-role");
  await click('[data-act="op"][data-v="no"]');
  await shot("02a-setup-role-remote-no");
  await click('[data-act="conn"][data-v="local"]');
  await shot("02b-setup-role-local-no");
  await click('[data-act="op"][data-v="yes"]');
  await shot("02c-setup-role-local-yes");
  await click('[data-act="conn"][data-v="both"]');
  await shot("02d-setup-role-both-yes");
  await click('[data-act="op"][data-v="no"]');
  await shot("02e-setup-role-both-no");
  // No server found: "On this PC" suggested (Windows, then Linux).
  await open({}, () => { S.sites = []; });
  await shot("02f-setup-role-none-found");
  await open({ linux: true }, () => { S.sites = []; });
  await click('[data-act="conn"][data-v="remote"]');
  await click('[data-act="op"][data-v="no"]');
  await shot("02g-setup-role-linux-display");
  // A PC where a display box can't be set up: nothing suggested, Next off.
  await open({ noDisplay: true });
  await click('[data-act="op"][data-v="no"]');
  await shot("02h-setup-role-display-unavailable");
  // Both: a server joining the site found: the site & library step; then a new site.
  await open();
  await click('[data-act="conn"][data-v="both"]');
  await next();
  await page.waitForSelector('[data-act="sitemode"]');
  await shot("03-setup-site-library-join");
  await click('[data-act="sitemode"][data-v="new"]');
  await page.fill("#siteName", "Example Church");
  await page.fill("#pcName", "Booth Server");
  await shot("03-setup-site-library-new");
  // A new site, installed: Done, with the code for the next PC.
  await next();
  await page.waitForSelector(".item input");
  await sleep(300);
  await next();
  await sleep(800);
  S.installed = { oriel: true, server: true, codex: true };
  setRun("done", [progress("oriel", "done", 100), progress("server", "done", 100)]);
  await tick();
  await shot("18-install-done-new-site");
  await next();
  await page.waitForSelector(".big-ok");
  await sleep(500);
  await shot("19-done-new-site-next-pc");
  // The next PC is another server: a site join code, asked for (collapsed until then); the
  // server here refusing it first, then a code ("Try again").
  S.siteCodeRefused = true;
  await click('[data-act="next-server"]');
  await page.waitForSelector('#next-server [data-act="next-server-new"]');
  await shot("19c-done-next-pc-server-refused");
  S.siteCodeRefused = false;
  await click('[data-act="next-server-new"]');
  await page.waitForSelector("#next-server .midcode");
  await shot("19b-done-next-pc-server-code");

  // ---- An operator station: install, then join ----
  await open();
  await click('[data-act="conn"][data-v="remote"]');
  await next();
  await page.waitForSelector(".item input");
  await sleep(300);
  await shot("04-install-ready");
  await click('[data-act="other"]');
  await click('[data-act="source"][data-v="file"]');
  await shot("04-install-another-way-file");
  await click('[data-act="source"][data-v="auto"]');
  await click('[data-act="other"]');
  await next();
  setRun("applying", [progress("oriel", "downloading", 43, { received: 190 * MB, total: 310 * MB })]);
  await tick();
  await shot("05-install-running");
  setRun("failed", [progress("oriel", "failed", 43, { message: "The download stopped at 62%. Check the cable or Wi-Fi, then try again. It carries on from 62%, not from the start.", details: "connection reset · received 192 of 310 MB", attempt: 1 })]);
  await tick();
  await click('[data-act="details"]');
  await shot("06-install-failed");
  S.installed.oriel = true;
  setRun("done", [progress("oriel", "done", 100)]);
  await tick();
  await shot("07-install-done");
  await next();
  await page.waitForSelector('[data-act="way"]');
  await shot("08-join-found");
  await click('[data-act="way"][data-v="code"]');
  await page.fill("#code", "482 913");
  await shot("09-join-code");
  await click('[data-act="way"][data-v="ask"]');
  await page.fill("#pcName", "Booth PC");
  await next();
  await tick();
  await shot("10-join-waiting");
  S.join = JOINED;
  await tick();
  await shot("11-done-operator");

  // ---- Joining: several sites, none found, a typed name ----
  for (const [name, list] of [["12-join-several", [SITE, SITE2]], ["13-join-none", []]]) {
    await open({}, () => { S.installed.oriel = true; S.sites = list; });
    await click('[data-act="conn"][data-v="remote"]');
    await next();
    await page.waitForSelector(".item input");
    await sleep(400);
    await next(); // nothing new to install: "Skip for now"
    await page.waitForSelector('[data-act="way"]');
    await shot(name);
  }
  await page.fill("#typed", "booth-server");
  await shot("14-join-typed");
  // From off site: an off-site join token pasted (synthetic), then asking to join (not on the
  // site yet), admitted and fetching its keys, and the rare case of an approval the site lost
  // (on the link, waiting with a check code); refused.
  await page.fill("#typed", "IDNJ1-AEBAGBAFAYDQQCIKBMGA2DQPCAIREEYUCULBOGAZDINRYHI6D4QCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAE");
  await shot("14b-join-offsite-token");
  S.join = { state: "waiting", server: "", serverName: "", expiresInSeconds: 3540, offSite: true, asking: true };
  await tick();
  await shot("14c-join-offsite-asking");
  S.join = { state: "waiting", server: "", serverName: "", expiresInSeconds: 0, offSite: true, note: "The site let this PC in: fetching its keys…" };
  await tick();
  await shot("14d-join-offsite-admitted");
  S.join = { state: "waiting", server: "http://127.0.0.1:5559", serverName: "BOOTH-SERVER", expiresInSeconds: 540, checkCode: "305718", offSite: true };
  await tick();
  await shot("14e-join-offsite-approval-lost");
  S.join = { state: "notJoined", problem: "The site didn't let this PC join (refused by the site's administrator): someone there refused it, the token was taken back, or nobody answered in time. It has stopped asking. Ask the site's administrator for a new one (Vesper Site Manager › Devices › Off-site join)." };
  await tick();
  await shot("14f-join-offsite-refused");
  S.join = { state: "notJoined" };

  // ---- A new server: Site Manager couldn't be had (done all the same); one without a desktop ----
  for (const [name, noDesktop] of [["missing", false], ["no-desktop", true]]) {
    await open({ linux: true, noDesktop }, () => { S.sites = []; });
    await click('[data-act="op"][data-v="no"]');
    await shot(`70-server-${name}-role`);
    await next();
    await page.fill("#siteName", "Example Church");
    await page.fill("#pcName", "Booth Server");
    await next();
    await page.waitForSelector(".item input");
    await sleep(300);
    await shot(`71-server-${name}-ready`);
    await next();
    await sleep(800);
    S.installed = { server: true, codex: true };
    setRun("done", [progress("server", "done", 100), ...(noDesktop ? [] : [progress("site-manager", "later", 0)])]);
    if (!noDesktop) S.run.missing = [missingApp("site-manager", MANAGER_NOTE)];
    await tick();
    await shot(`72-server-${name}-installed`);
    await next();
    await page.waitForSelector(".big-ok");
    await sleep(500);
    await page.setViewportSize({ width: 760, height: 900 });
    await shot(`73-server-${name}-done`);
    await page.setViewportSize({ width: 760, height: 560 });
  }

  // ---- A display box on Linux: finish on the TV, done ----
  await open({ linux: true });
  await click('[data-act="conn"][data-v="remote"]');
  await click('[data-act="op"][data-v="no"]');
  await next();
  await page.waitForSelector(".item input");
  await sleep(300);
  await shot("15-install-ready-display-linux");
  S.installed.display = true;
  await next();
  setRun("done", [progress("display", "done", 100)]);
  await tick();
  await next();
  await page.waitForSelector('[data-act="way"]');
  await click('[data-act="way"][data-v="tv"]');
  await shot("16-join-finish-on-tv");
  await next();
  await page.waitForSelector(".big-ok");
  await shot("17-done-display");

}

async function windowShots() {
  // ---- The window: a PC doing both jobs, Oriel with an update ----
  fresh();
  Object.assign(S, { role: "both", roleChosen: true, firstRun: false, installed: { oriel: true, "site-manager": true, server: true, codex: true }, site: { mode: "new", name: "Example Church" }, library: "here",
    join: JOINED, available: { "vesper-oriel": "0.2.1" }, channel: { server: SITE.url, lastReport: "2026-11-29T10:00:00Z", problem: null, lastReached: before(0.5), github: SITE_GITHUB() } });
  setRun("done", []);
  await page.setViewportSize({ width: 800, height: 600 });
  await page.goto(BASE + "/");
  await programs();
  await sleep(400);
  await shot("20-window-products");
  // Site settings: Vesper Site Manager at this PC's server (Both); in the tray app's window, through the tray.
  const siteHref = () => page.getAttribute('[data-act="site-settings"][data-v="head"]', "href");
  if ((await siteHref()) !== "vesper-site-manager://open?server=127.0.0.1%3A5555") console.error("unexpected Site settings link:", await siteHref());
  await page.goto(BASE + "/?in=tray");
  await programs();
  if ((await siteHref()) !== "/tray/do/open-url?u=" + encodeURIComponent("vesper-site-manager://open?server=127.0.0.1%3A5555")) console.error("unexpected Site settings link in the tray:", await siteHref());
  await page.hover('[data-act="site-settings"][data-v="head"]');
  await shot("20b-window-site-settings-tray");
  // The tray window's own size.
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("20c-window-site-settings-440");
  await page.setViewportSize({ width: 800, height: 600 });
  await page.goto(BASE + "/");
  await programs();
  await click('[data-product="vesper-oriel"] [data-act="update-ask"]');
  await shot("21-window-update-ask");
  S.product["vesper"] = { state: "failed", restarts: 3 };
  S.available = {};
  await tick();
  await shot("22-window-crashed");
  S.product = {};
  S.channel = { ...S.channel, problem: "can't reach 192.0.2.10:5555: connection refused" };
  await goHome();
  await tick();
  await shot("23-window-server-unreachable");
  S.channel = { ...S.channel, problem: null };
  S.join = { state: "waiting", server: SITE.url, serverName: SITE.site, expiresInSeconds: 540, checkCode: "305718" };
  await tick();
  await shot("23b-window-waiting-code");
  // The alert stays in view while the apps scroll under it.
  await page.evaluate(() => { const p = document.getElementById("panel"); p.scrollTop = p.scrollHeight; });
  await sleep(200);
  await shot("23c-window-waiting-scrolled");
  S.join = JOINED;
  await programs();
  await click('[data-act="tab"][data-v="diag"]');
  await page.waitForSelector(".check");
  await shot("24-window-diagnostics");
  await click('[data-act="tab"][data-v="logs"]');
  await page.waitForSelector("#logtext");
  await sleep(300);
  await shot("25-window-logs");
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  await shot("26-window-this-pc");
  await click('[data-act="pc-name-edit"]');
  await page.fill("#pcNameEdit", "Booth PC");
  await page.selectOption('select[data-k="updates"]', "nightly");
  await page.selectOption('select[data-k="releaseChannel"]', "beta");
  await click('[data-act="check-now"]');
  await tick();
  await shot("26b-window-this-pc-edited-checked");
  await click('[data-act="pc-name-save"]');
  await tick();
  await shot("26c-window-this-pc-saved");

  // ---- "Install now" on an app the server goes without: its Install button in the table and on
  // home, asking while a service is on, under way, then a try that failed ----
  await click('[data-act="tab"][data-v="products"]');
  delete S.installed["site-manager"];
  setRun("done", []);
  S.run.missing = [missingApp("site-manager", `Site Manager isn't installed yet: it is downloaded. ${LATER}`)];
  S.serviceOn = true;
  await tick();
  const manager = '[data-product="vesper-site-manager"]';
  await page.waitForSelector(`${manager} [data-act="manage"]`);
  await shot("74-window-not-installed-yet");
  await click(`${manager} [data-act="manage"]`);
  await page.waitForSelector('[data-act="install-now-yes"]');
  await shot("75-window-install-now-ask");
  await click('[data-act="install-now-no"]');
  await goHome();
  await shot("75b-home-not-installed-yet");
  await click('[data-act="home"][data-key="site-manager"]');
  await page.waitForSelector('[data-testid="home-install-ask"]');
  await shot("75c-home-install-now-ask");
  await click('[data-act="install-now-yes"]');
  await page.waitForSelector('[data-act="home"][data-key="site-manager"].work');
  S.run.products = [progress("site-manager", "downloading", 42)];
  await tick();
  await shot("76-home-install-now-downloading");
  S.run.products = [progress("site-manager", "later", 0)];
  S.run.missing = [missingApp("site-manager", MANAGER_NOTE)];
  await tick();
  await page.waitForSelector('[data-testid="home-apps"] .what.bad');
  await shot("77-home-install-now-failed");
  await programs();
  await shot("77b-window-install-now-failed");
  await page.setViewportSize({ width: 440, height: 640 });
  await shot("77c-window-install-now-failed-440");
  await page.setViewportSize({ width: 800, height: 600 });
  S.serviceOn = false;
  S.installed["site-manager"] = true;
  setRun("done", []);
  await tick();

  // ---- Open an app (in the tray app's window), and updates managed by the site ----
  const keepAvailable = S.available;
  const keepWhen = S.settings.updates;
  await page.goto(BASE + "/?in=tray");
  await programs();
  Object.assign(S.installed, { transept: true });
  S.available = { "vesper-launcher": "0.2.1" };
  S.settings.updates = "ask";
  await page.waitForSelector('[data-act="open-app"]');
  await tick();
  await shot("60-window-open-apps");
  if ((await page.textContent('[data-product="vesper-oriel"] [data-act="open-app"]'))?.trim() !== "Open Oriel") console.error("a closed app's button doesn't say Open");
  await click('[data-product="vesper-oriel"] [data-act="open-app"]');
  await sleep(300);
  if (S.launched !== "vesper-oriel") console.error("Open didn't ask the tray app to start Oriel:", S.launched);
  // The tray app says Oriel is open in this session: "Running"; Transept closed.
  await page.evaluate(() => dispatchEvent(new CustomEvent("vesper-open-apps", { detail: ["vesper-oriel"] })));
  await sleep(300);
  await shot("60b-window-app-open");
  for (const [product, button] of [["vesper-oriel", "Running Oriel"], ["vesper-transept", "Open Transept"]]) {
    const text = (await page.textContent(`[data-product="${product}"] [data-act="open-app"]`))?.trim();
    if (text !== button) console.error(`${product}'s button isn't ${button}:`, text);
  }
  S.launched = null;
  await click('[data-product="vesper-oriel"] [data-act="open-app"]');
  await sleep(300);
  if (S.launched !== "vesper-oriel") console.error("Running didn't ask the tray app to bring Oriel forward:", S.launched);
  await page.evaluate(() => dispatchEvent(new CustomEvent("vesper-open-apps", { detail: [] })));
  // Transept didn't open (the tray app said why); Oriel is being updated (Open waits).
  S.opened = { "vesper-transept": { at: before(0.2), problem: "it closed as it started (exit code: 1)" } };
  S.product["vesper-oriel"] = { state: "updating" };
  await tick();
  await shot("61-window-open-failed-and-updating");
  S.opened = {};
  S.product = {};
  // The Launcher's own update: shown under way, then why it didn't happen.
  S.product["vesper-launcher"] = { state: "updating" };
  await tick();
  await page.evaluate(() => document.querySelector('[data-product="vesper-launcher"]')?.scrollIntoView({ block: "center" }));
  await shot("62-window-launcher-updating");
  S.product["vesper-launcher"] = { lastUpdate: { from: "0.2.0", to: "0.2.1", result: "failed", message: 'the update to 0.2.1 didn\'t start, so nothing changed: Windows didn\'t run its scheduled task "Vesper Launcher Update" (Task Scheduler shows why). Try again.', at: before(1) } };
  await tick();
  await page.evaluate(() => document.querySelector('[data-product="vesper-launcher"]')?.scrollIntoView());
  await shot("63-window-launcher-update-failed");
  S.product = {};
  // The site manages this PC's updates: no Update here, one sentence says so.
  S.local = false;
  S.available = { "vesper-oriel": "0.2.1", "vesper-launcher": "0.2.1" };
  await tick();
  await page.evaluate(() => { const p = document.getElementById("panel"); if (p) p.scrollTop = 0; });
  await shot("64-window-updates-managed");
  if (await page.$('[data-act="update-ask"]')) console.error("an Update button while the site manages updates");
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  await page.waitForSelector('select[data-k="updates"][disabled]');
  await page.evaluate(() => document.querySelector('[data-testid="updates-managed"]')?.scrollIntoView({ block: "center" }));
  await shot("65-window-this-pc-updates-managed");
  S.local = true;
  // An app's update waits until it is closed (Windows): the window asks (the tray app brings
  // it to the front); Later leaves a line on the card; Close and update asks the tray app to
  // close the app.
  S.available = { "vesper-oriel": "0.2.1" };
  S.product["vesper-oriel"] = { state: "needsClose", waiting: { to: "0.2.1", since: before(0.2), later: false, closing: false, asking: false } };
  await click('[data-act="tab"][data-v="products"]');
  await tick();
  await page.waitForSelector('[data-testid="waiting-dialog"]');
  await shot("66-window-update-waiting-ask");
  await click('[data-act="waiting-later"]');
  await sleep(300);
  await tick();
  if (await page.$('[data-testid="waiting-dialog"]')) console.error("the waiting question stayed after Later");
  await page.evaluate(() => document.querySelector('[data-product="vesper-oriel"]')?.scrollIntoView({ block: "center" }));
  await shot("67-window-update-waiting-later");
  S.product["vesper-oriel"].waiting.later = false;
  await tick();
  await page.waitForSelector('[data-testid="waiting-dialog"]');
  await click('[data-act="waiting-close"]');
  await sleep(300);
  if (S.closeApp !== "vesper-oriel") console.error("Close and update didn't ask the tray app to close Oriel:", S.closeApp);
  await tick();
  await page.evaluate(() => document.querySelector('[data-product="vesper-oriel"]')?.scrollIntoView({ block: "center" }));
  await shot("68-window-update-waiting-closing");
  S.product = {};
  S.available = keepAvailable;
  S.settings.updates = keepWhen;
  delete S.installed.transept;
  // Back to the window as it was (This PC, outside the tray app).
  await page.goto(BASE + "/");
  await programs();
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  // B27: the sites this PC's IDN Node remembers (read-only), after it came back by itself.
  S.idnSites = {
    program: "Vesper Mosaic",
    sites: [
      { name: "Example Church", active: true, found: true, joined: true },
      { name: "Example Chapel", active: false, found: false, joined: true },
      { name: "Example Hall", active: false, found: true, joined: true, revoked: true },
    ],
    notice: { kind: "switched", site: "Example Church", from: "Example Chapel", auto: true, text: "", at: 1800000000 },
  };
  await tick();
  await page.waitForSelector('[aria-label="Sites this PC remembers"]');
  await page.locator('[aria-label="Sites this PC remembers"]').scrollIntoViewIfNeeded();
  await sleep(200);
  await shot("26d-window-this-pc-idn-sites");
  S.idnSites = null;
  // Large screens.
  for (const [w, h] of [[1366, 768], [1920, 1080]]) {
    await page.setViewportSize({ width: w, height: h });
    await click('[data-act="tab"][data-v="products"]');
    await sleep(400);
    await shot(`50-window-products-${w}`);
    await click('[data-act="tab"][data-v="pc"]');
    await sleep(400);
    await shot(`51-window-this-pc-${w}`);
  }
  // Nothing waiting ("Up to date as of …"): from the site's server, then from GitHub directly.
  const keep = { available: S.available, channel: S.channel, lastCheck: S.lastCheck, join: S.join };
  S.available = {};
  S.lastCheck = { at: before(0.5), source: "site", found: {} };
  for (const [w, h] of [[1366, 768], [1920, 1080]]) {
    await page.setViewportSize({ width: w, height: h });
    await click('[data-act="tab"][data-v="products"]');
    await tick();
    await page.waitForSelector('[data-testid="update-source"]');
    await shot(`52-window-up-to-date-site-${w}`);
  }
  S.join = { state: "notJoined" };
  S.channel = { server: null, lastReport: null, problem: null };
  S.github = { direct: true, status: { lastCheck: before(40) } };
  S.lastCheck = { at: before(40), source: "github", found: {} };
  await page.setViewportSize({ width: 1366, height: 768 });
  await tick();
  await shot("52c-window-source-github-direct-1366");
  Object.assign(S, keep);
  S.github = null;
  await page.setViewportSize({ width: 800, height: 600 });
  await tick();
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  // The site runs on this PC (its own server): no Leave, but why and how to stop running it.
  S.siteHere = { siteName: SITE.site, serverName: SITE.name };
  for (const [w, h] of [[1366, 768], [1920, 1080]]) {
    await page.setViewportSize({ width: w, height: h });
    await tick();
    await page.waitForSelector('[data-testid="leave-card"][data-kind="here"]');
    await page.locator('[data-testid="leave-card"]').scrollIntoViewIfNeeded();
    await sleep(200);
    await shot(`53-window-leave-site-here-${w}`);
  }
  if (await page.$('[data-act="leave-ask"]')) console.error("the site's own PC still offers Leave the site");
  S.siteHere = null;
  await page.setViewportSize({ width: 800, height: 600 });
  await tick();
  await page.waitForSelector('[data-act="leave-ask"]');
  await click('[data-act="leave-ask"]');
  await shot("27-window-leave-dialog");
  await page.keyboard.press("Escape");

  // ---- Uninstall: Both on this PC removes the server (no questions) ----
  await click('[data-act="tab"][data-v="products"]');
  await page.waitForSelector('[data-act="manage"][data-key="server"]');
  await tick();
  await page.evaluate(() => { const p = document.getElementById("panel"); p.scrollTop = p.scrollHeight; });
  await sleep(200);
  await shot("27b-programs-uninstall");
  await click('[data-act="manage"][data-key="server"]');
  await page.waitForSelector(".review-row");
  await sleep(400);
  await shot("28-remove-server-review");
  await click('[data-act="warn-ok"]');
  await next();
  await sleep(300);
  if (S.lastPut?.role !== "both" || S.lastPut?.products?.server !== false || S.lastPut?.site?.name !== "Example Church") console.error("unexpected PUT /machine:", JSON.stringify(S.lastPut));
  setRun("applying", [{ ...progress("server", "removing", 50), action: "remove" }]);
  await tick();
  await shot("29-remove-server-running");

  // ---- The smallest window (380×480) ----
  setRun("done", []);
  Object.assign(S.installed, { server: false, codex: false });
  await click('[data-act="setup-close"]');
  await page.setViewportSize({ width: 380, height: 480 });
  await tick();
  await shot("30-window-small");
  await open();
  await page.setViewportSize({ width: 380, height: 480 });
  await shot("31-setup-role-small");

}

async function otherShots() {
  // ---- An Operator station whose site's server can't be reached: leave and join again ----
  fresh();
  Object.assign(S, { role: "operator", roleChosen: true, firstRun: false, installed: { oriel: true, "site-manager": true }, join: JOINED,
    channel: { server: SITE.url, lastReport: "2026-11-29T06:00:00Z", problem: "can't reach 192.0.2.10:5555: connection refused" } });
  setRun("done", []);
  await page.setViewportSize({ width: 760, height: 560 });
  await page.goto(BASE + "/");
  await page.waitForSelector(".alert.bad");
  await sleep(400);
  await shot("31b-operator-server-unreachable");
  await programs();
  if ((await page.getAttribute('[data-act="site-settings"][data-v="head"]', "href")) !== "vesper-site-manager://open?server=192.0.2.10%3A5555") console.error("an operator station's Site settings isn't Vesper Site Manager at the site's server");
  await goHome();
  await click('.alert.bad [data-act="leave-ask"]');
  await shot("31c-operator-unreachable-leave-dialog");
  await click('[data-act="leave"]');
  await tick();
  await shot("31d-operator-left-join-again");
  await programs();
  if (await page.$('[data-act="site-settings"]')) console.error("Site settings shown without a site");
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  await shot("31e-this-pc-no-site");

  // ---- A PC an earlier Launcher set up (role not chosen here, first run not finished): no setup ----
  fresh();
  Object.assign(S, { role: "both", roleChosen: false, firstRun: true, installed: { oriel: true, server: true, codex: true }, site: { mode: "new" },
    join: JOINED, sites: [{ ...SITE, here: true }], channel: { server: SITE.url, lastReport: "2026-11-29T10:00:00Z", problem: null } });
  setRun("done", []);
  await page.goto(BASE + "/");
  await programs();
  await tick();
  if (await page.$(".wz-head")) console.error("the setup opened by itself on a PC an earlier Launcher set up");
  await shot("32-legacy-products");
  await click('[data-act="tab"][data-v="pc"]');
  await sleep(300);
  await shot("33-legacy-this-pc");
  // Uninstall the server: the review, with its warning to confirm.
  await click('[data-act="tab"][data-v="products"]');
  await page.waitForSelector('[data-act="manage"][data-key="server"]');
  await click('[data-act="manage"][data-key="server"]');
  await page.waitForSelector(".review-row");
  await sleep(400);
  await click('[data-act="warn-ok"]');
  await shot("35-legacy-remove-server-review");
  await next();
  await sleep(300);
  setRun("applying", [{ ...progress("server", "removing", 50), action: "remove" }]);
  await tick();
  await shot("36-legacy-remove-server-running");

  // ---- A first setup on a PC that has the server: Operator station removes it, confirmed ----
  await open({}, () => { S.installed = { server: true, codex: true }; });
  await click('[data-act="conn"][data-v="remote"]');
  await next();
  await page.waitForSelector(".item input");
  await sleep(400);
  await shot("37-install-confirm-remove-server");
  await click('[data-act="warn-ok"]');
  await next();
  await tick();
  await shot("38-install-removing-server");

  // ---- The tray's flyout, at its size: all good, working, attention, not answering ----
  const tray = await ctx.newPage();
  await tray.setViewportSize({ width: 330, height: 420 });
  const flyout = async (name) => {
    await tray.goto(BASE + "/tray");
    await tray.waitForSelector(".item");
    await sleep(400);
    const h = await tray.evaluate(() => Math.ceil(document.getElementById("fly").getBoundingClientRect().height));
    await tray.setViewportSize({ width: 330, height: h });
    await shot(name, tray);
  };
  // As it is now (no reload: what a click left on it).
  const flyout_now = async (name) => {
    const h = await tray.evaluate(() => Math.ceil(document.getElementById("fly").getBoundingClientRect().height));
    await tray.setViewportSize({ width: 330, height: h });
    await shot(name, tray);
  };
  fresh();
  Object.assign(S, { role: "operator", firstRun: false, installed: { oriel: true }, join: JOINED, channel: { server: SITE.url, lastReport: "2026-11-29T06:00:00Z", problem: null } });
  await flyout("40-tray-ok");
  if (!(await tray.$('[data-do="launch:vesper-oriel"]'))) console.error("the flyout's Oriel doesn't open it through the tray app");
  // Oriel open in this session (the tray app says), Transept closed.
  S.installed = { oriel: true, transept: true };
  await flyout("40d-tray-app-open");
  await tray.evaluate(() => dispatchEvent(new CustomEvent("vesper-open-apps", { detail: ["vesper-oriel"] })));
  await sleep(300);
  await flyout_now("40d-tray-app-open");
  for (const [product, state] of [["vesper-oriel", "Running"], ["vesper-transept", "Open"]]) {
    const row = `[data-do="launch:${product}"]`;
    if ((await tray.textContent(`${row} .state`))?.trim() !== state) console.error(`the flyout's ${product} isn't ${state}:`, await tray.textContent(`${row} .state`));
  }
  S.installed = { oriel: true };
  // Oriel didn't open: the tray app said why.
  S.opened = { "vesper-oriel": { at: before(0.2), problem: "it didn't start: The system cannot find the file specified. (os error 2)" } };
  await flyout("40c-tray-open-failed");
  S.opened = {};
  // A display box (no Oriel): Site settings in the browser, at the site's server.
  S.installed = { display: true };
  await flyout("40b-tray-display-site-in-browser");
  if ((await tray.getAttribute('[data-do="site"]', "title")) !== "192.0.2.10:5555") console.error("the flyout's Site settings isn't at the site's server");
  S.installed = { oriel: true };
  S.available = { "vesper-oriel": "0.2.1" };
  await tray.click('[data-do="check"]');
  await sleep(500);
  await flyout_now("44-tray-checked");
  await tray.click('[data-do="check"]');
  await sleep(500);
  await flyout_now("45-tray-checked-too-soon");
  S.available = {}; S.lastCheck = null;
  setRun("applying", [progress("oriel", "installing", 60)]);
  await flyout("41-tray-working");
  setRun("done", []);
  S.installed.server = true;
  S.product["vesper"] = { state: "failed", restarts: 3 };
  await flyout("42-tray-attention");
  S.product = {};
  S.link = { proxy: "http://127.0.0.1:5559", enrolled: true, connected: false, pairAgain: false, site: "Example Church" };
  await flyout("46-tray-connecting");
  if (!(await tray.textContent('[data-do="check"]')).includes("Check for updates")) console.error("the flyout says it updates while the PC only connects");
  S.link = { enrolled: false, connected: false, pairAgain: true, site: "Example Church" };
  await flyout("47-tray-pair-again");
  S.dead = true;
  await flyout("43-tray-not-answering");
}
