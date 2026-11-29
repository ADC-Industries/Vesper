// Screenshots of the Vesper Launcher's window (the tray app shows the Launcher's own page) and
// its first-run wizard, for design reviews. It runs the real Launcher service (a debug build)
// against a tiny stand-in for the site's server, with synthetic data only.
//
//   cargo build -p vesper-launcher
//   node apps/launcher-tray/shots.mjs [<output folder>]
//
// Uses Oriel's Playwright (apps/control: `npm ci` there first) and the same headless Chromium
// (ORIEL_CHROMIUM overrides it). The PNGs (440×640, the tray window's size) are never committed.

import { execFileSync, spawn } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "../control/node_modules/playwright-core/index.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const OUT = resolve(process.argv[2] ?? join(tmpdir(), "launcher-shots"));
const TARGET = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
const CHROMIUM =
  process.env.ORIEL_CHROMIUM ??
  join(homedir(), ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
mkdirSync(OUT, { recursive: true });

// Vesper Mosaic Display's package for the display box role, signed with a throwaway key
// (minisign, as scripts/release.sh signs), and fakes for apt, dpkg-query, the box's program and
// its loopback API: the role really installs, starts and joins it, on nothing of this machine.
const dir = mkdtempSync(join(tmpdir(), "launcher-shots-"));
const MINISIGN = process.env.MINISIGN ?? (existsSync(join(homedir(), ".local/bin/minisign")) ? join(homedir(), ".local/bin/minisign") : "minisign");
execFileSync(MINISIGN, ["-G", "-W", "-p", join(dir, "shots.pub"), "-s", join(dir, "shots.key")], { stdio: "ignore" });
const mosaicDeb = join(dir, "vesper-mosaic-display_0.1.0-1_amd64.deb");
writeFileSync(mosaicDeb, "version=0.1.0\n");
execFileSync(MINISIGN, ["-S", "-s", join(dir, "shots.key"), "-m", mosaicDeb, "-t", "vesper-package product=vesper-mosaic-display version=0.1.0 platform=linux-x86_64"], { stdio: "ignore" });
const fakes = join(dir, "bin");
const db = join(dir, "dpkg");
mkdirSync(fakes, { recursive: true });
mkdirSync(db, { recursive: true });
for (const f of ["lock", "lock-frontend"]) writeFileSync(join(db, f), "");
const fake = (name, text) => {
  writeFileSync(join(fakes, name), text);
  chmodSync(join(fakes, name), 0o755);
};
fake("apt-get", `#!/bin/sh\nfor a; do pkg=$a; done\nsed -n 's/^version=//p' "$pkg" | tr -d '\\n' > '${db}/installed'\n`);
fake("dpkg-query", `#!/bin/sh\ncase "$*" in *vesper-mosaic-display*) [ -s '${db}/installed' ] && printf 'installed\\t%s' "$(cat '${db}/installed')" && exit 0;; esac\nexit 1\n`);
// The box's program: the first code is refused (a failed step), the next one joins.
fake("vesper-mosaic-display", `#!/bin/sh\nif [ ! -e '${db}/refused' ]; then touch '${db}/refused'; echo 'vesper-mosaic-display: the IDN Node refused the code: the code has expired' >&2; exit 1; fi\nsleep 3; touch '${db}/joined'; echo "the code went to this machine's IDN Node"\n`);
const box = createServer((req, res) => {
  if (!existsSync(join(db, "installed"))) return json(res, 503, {});
  json(res, 200, { product: "vesper-mosaic-display", version: readFileSync(join(db, "installed"), "utf8"), api: 1, capabilities: [], machine: "m", ...(existsSync(join(db, "joined")) ? { fingerprint: "fp-synthetic" } : {}) });
});
await new Promise((r) => box.listen(0, "127.0.0.1", r));

// The site's server, as far as the Launcher sees it: its info, a pairing that waits for
// approval until `approve()`, reports, a newer package in the channel (and Vesper Mosaic
// Display), the machine's join code, and a product's health.
let approved = false;
const json = (res, status, body) => {
  res.writeHead(status, { "Content-Type": "application/json" });
  res.end(JSON.stringify(body));
};
const site = createServer((req, res) => {
  const u = req.url;
  if (u === "/api/v1/server") return json(res, 200, { name: "Main Server", version: "0.1.0" });
  if (u === "/api/v1/pair" && req.method === "POST") return json(res, 202, { pairingId: "0123456789abcdef", expiresInSeconds: 600 });
  if (u.startsWith("/api/v1/pair/"))
    return approved ? json(res, 200, { token: "idn1.synthetic.key", clientId: "a1b2c3d4" }) : json(res, 202, { pairingId: "0123456789abcdef", expiresInSeconds: 540 });
  if (u.endsWith("/join-code") && req.method === "POST") return json(res, 200, { code: "482913", expiresInSeconds: 600 });
  if (u.startsWith("/api/v1/updates/launchers/")) return json(res, 200, { actions: [] });
  if (u === "/api/v1/updates/packages/m1/file") return res.end(readFileSync(mosaicDeb));
  if (u === "/api/v1/updates/packages/m1/signature") return res.end(readFileSync(mosaicDeb + ".minisig"));
  if (u === "/api/v1/updates/packages")
    return json(res, 200, [
      { id: "p1", product: "vesper", version: "0.2.0", platform: "linux-x86_64", fileName: "vesper_0.2.0-1_amd64.deb", size: 1, sha256: "", keyId: "", trustedComment: "", uploadedAt: "2026-11-25T10:00:00Z" },
      { id: "m1", product: "vesper-mosaic-display", version: "0.1.0", platform: "linux-x86_64", fileName: "vesper-mosaic-display_0.1.0-1_amd64.deb", size: 14, sha256: "", keyId: "", trustedComment: "", uploadedAt: "2026-11-25T10:00:00Z" },
    ]);
  json(res, 404, { error: { code: "notFound", message: "no such route" } });
});
await new Promise((r) => site.listen(0, "127.0.0.1", r));
const sitePort = site.address().port;
// A stand-in for GitHub: Vesper's releases ("Add app" lists the ones this machine can run).
// Packages aren't served: the shots don't install anything.
const ghRelease = (tag, files) => ({ tag_name: tag, prerelease: false, draft: false, assets: files.map((name) => ({ name, size: 1, browser_download_url: `http://127.0.0.1:${gh.address().port}/download/${tag}/${name}` })) });
const ghManifests = {
  "oriel-v0.2.0": { assets: [{ product: "vesper-oriel", platform: "linux-x86_64", file: "vesper-oriel_0.2.0_amd64.deb" }] },
  // The retired IDN Node's old line: no longer offered.
  "idn-node-v0.3.8-beta18": { assets: [{ product: "vesper-idn-node", platform: "linux-x86_64", file: "vesper-idn-node_0.3.8~beta18-1_amd64.deb" }] },
};
const gh = createServer((req, res) => {
  const u = req.url;
  if (u.startsWith("/repos/"))
    return json(res, 200, Object.entries(ghManifests).map(([tag, m]) => ghRelease(tag, ["manifest.json", ...m.assets.flatMap((a) => [a.file, a.file + ".minisig"])])));
  const m = /^\/download\/([^/]+)\/manifest\.json$/.exec(u);
  if (m && ghManifests[m[1]]) return json(res, 200, ghManifests[m[1]]);
  json(res, 404, { message: "Not Found" });
});
await new Promise((r) => gh.listen(0, "127.0.0.1", r));
// The product's health check: the installed Vesper answers with its version.
const product = createServer((req, res) => json(res, 200, { version: "0.1.0" }));
await new Promise((r) => product.listen(0, "127.0.0.1", r));

const state = join(dir, "state");
mkdirSync(state, { recursive: true });
writeFileSync(join(state, "manifest.json"), JSON.stringify({ products: { vesper: { version: "0.1.0", previous: "0.0.9" } } }));
writeFileSync(
  join(dir, "vesper.log"),
  ["Vesper 0.1.0 starting", "data folder: /var/lib/vesper", "GPU: software renderer", "API on 0.0.0.0:5555", "Site: joined Main Server", "screen 1: output started"].map((l, i) => `2026-11-25T09:0${i}:00Z  INFO ${l}`).join("\n"),
);
// A saved IDN doctor report (synthetic, documentation addresses) the diagnostics page shows
// instead of running IDN's checks on the build machine, and `systemctl` (the roles' steps
// succeed without touching this machine).
const idnDir = join(dir, "idn");
mkdirSync(idnDir, { recursive: true });
const check = (group, id, title, status, explanation, extra = {}) => ({ id, group, title, status, explanation, ...extra });
const doctorReport = join(dir, "doctor.json");
writeFileSync(
  doctorReport,
  JSON.stringify({
    schema: 1,
    started_unix_ms: Date.parse("2026-11-25T09:10:00Z"),
    duration_ms: 6200,
    checks: [
      check("network", "network.interface", "Network interface", "ok", "Wired, 1000 Mbit/s, 192.0.2.20.", { subject: "eth0" }),
      check("network", "network.multicast_route", "Multicast route", "ok", "The routing table has a default route."),
      check("node", "node.running", "IDN Node", "skipped", "No IDN Node runs on this machine."),
      check("clock", "clock.site", "Site clock", "skipped", "Not checked: no IDN Node keeps the site clock here."),
      check("firewall", "firewall.status", "Firewall", "ok", "No firewall is on."),
      check("shared_network", "shared_network.devices", "Phones, TVs and speakers", "warning", "14 devices announce themselves on this network (TVs, speakers).", {
        fix: "Put the AV equipment on its own network or VLAN, away from guests' phones and office devices.",
      }),
      check("discovery", "discovery.sources", "Sources", "ok", "3 sources found by mDNS."),
      check("discovery", "discovery.source", "Source", "ok", "Reachable in 2 ms.", { subject: "MAIN-SERVER (Screen 1)" }),
    ],
    facts: {
      host: "sanctuary-box", os: "linux", arch: "x86_64",
      interfaces: [{ name: "eth0", addr: "192.0.2.20", up: true, physical: true, wireless: false, speed_mbps: 1000 }],
      multicast_route: true, mdns_responder: "avahi", mdns_service_types: 9, consumer_devices: ["AirPlay", "Chromecast"],
      node: null, clock: null, firewall: { active: false, names: [] },
      discovery: { server: null, sources: [] }, media: [], gpu: null,
    },
  }),
);
const apiPort = 15000 + Math.floor(Math.random() * 20000);
writeFileSync(
  join(dir, "launcher.json"),
  JSON.stringify({
    stateDir: state,
    listen: `127.0.0.1:${apiPort}`,
    keyDir: null,
    keys: [readFileSync(join(dir, "shots.pub"), "utf8")],
    machineName: "Sanctuary Box",
    platform: "linux-x86_64",
    healthTimeoutSecs: 5,
    checkIntervalSecs: 1,
    products: [
      { product: "vesper", name: "Vesper", install: { kind: "deb", units: ["vesper.service"] }, healthUrl: `http://127.0.0.1:${product.address().port}/api/v1/server`, logFile: join(dir, "vesper.log") },
      { product: "oriel", name: "Vesper Oriel", install: { kind: "dir" }, healthUrl: "http://127.0.0.1:9/api/v1/server" },
    ],
    system: {
      systemctl: "/bin/true", idnDir, idnDoctorReport: doctorReport,
      mosaicDisplay: join(fakes, "vesper-mosaic-display"), mosaicDisplayAddr: `127.0.0.1:${box.address().port}`,
      systemdDir: join(dir, "systemd"), mosaicJoinWaitSecs: 20,
    },
    dpkg: { apt: join(fakes, "apt-get"), query: join(fakes, "dpkg-query"), adminDir: db, aptArchives: join(dir, "apt") },
    github: { api: `http://127.0.0.1:${gh.address().port}`, repository: "example/vesper" },
  }),
);
const launcher = spawn(join(TARGET, "debug/vesper-launcher"), ["--config", join(dir, "launcher.json")], { stdio: ["ignore", "ignore", "inherit"] });
const base = `http://127.0.0.1:${apiPort}/`;
for (let i = 0; ; i++) {
  try { if ((await fetch(base + "launcher/v1/status")).ok) break; } catch {}
  if (i > 100) throw new Error("the Launcher didn't start");
  await sleep(100);
}

const browser = await chromium.launch({ executablePath: CHROMIUM });
const page = await browser.newPage({ viewport: { width: 440, height: 640 } });
page.on("console", (m) => m.type() === "error" && console.error("console:", m.text()));
page.on("pageerror", (e) => console.error("page error:", e.message));
const shot = async (name) => {
  await sleep(300);
  await page.screenshot({ path: join(OUT, `launcher-${name}.png`) });
  console.log(join(OUT, `launcher-${name}.png`));
};
try {
  await page.goto(base);
  await page.waitForSelector(".role");
  await shot("1-wizard-roles");
  // (A machine with the server shows "Presentation server" chosen already.)
  if (!(await page.isChecked('[data-role="presentation"]'))) await page.click('[data-role="presentation"]');
  await shot("1-wizard-roles-chosen");
  await page.click('[data-act="roles-next"]');
  await page.waitForSelector("#server");
  await sleep(2000); // the network search
  await page.fill("#server", `127.0.0.1:${sitePort}`);
  await shot("2-wizard-join");
  await page.click('[data-act="join"]');
  await page.waitForSelector(".spinner");
  await shot("3-wizard-waiting");
  approved = true;
  await page.waitForSelector(".big-ok", { timeout: 10000 });
  await shot("4-wizard-joined");
  await page.click('[data-act="finish"]');
  await page.waitForSelector(".product");
  await sleep(2500); // a report, with the channel's newer version
  await shot("5-products");
  await page.click('[data-product="vesper"] [data-act="logs"]');
  await page.waitForSelector("#logtext");
  await shot("6-logs");
  await page.click('[data-act="logs-close"]');
  await page.waitForSelector(".product");
  // "Set up this machine" again, at the smallest window size.
  await page.click('[data-act="wizard"]');
  await page.waitForSelector(".big-ok");
  await page.setViewportSize({ width: 380, height: 520 });
  await shot("7-wizard-small");
  await page.setViewportSize({ width: 440, height: 640 });
  await page.click('[data-act="finish"]');
  await page.waitForSelector(".product");
  // Diagnostics: IDN's checks explained, the machine's status, Copy report.
  await page.click('[data-act="diagnostics"]');
  await page.waitForSelector(".headline", { timeout: 15000 });
  await shot("8-diagnostics");
  await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
  await shot("8-diagnostics-bottom");
  await page.click('[data-act="diag-close"]');
  await page.waitForSelector(".product");
  // A display box: Vesper Mosaic Display installed from the site's channel and started; the
  // site's first code is refused (the step says why), the next run joins.
  const roles = () => fetch(base + "launcher/v1/setup", { method: "PUT", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ roles: ["display"] }) });
  await roles();
  await page.waitForSelector(".rolesteps .failed", { timeout: 20000 });
  await shot("9-roles-display-join-failed");
  await roles();
  await page.waitForSelector(".chip.busy", { timeout: 10000 });
  await shot("9-roles-display-joining");
  await page.waitForFunction(() => document.body.innerText.includes("Set up as: Display box"), null, { timeout: 20000 });
  await shot("9-roles-display-done");
  // Add app: what this display box can run and doesn't have, from GitHub and the site's server.
  await page.click('[data-act="add-open"]');
  await page.waitForSelector('[data-act="add-install"]', { timeout: 10000 });
  await shot("10-add-app");
} finally {
  await browser.close();
  launcher.kill();
  site.close();
  product.close();
  gh.close();
  box.close();
}
