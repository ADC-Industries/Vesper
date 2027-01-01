// Unit tests of the Launcher screens' logic (logic.ts), ported from the hand-written window's
// logic.test.mjs. (`VL` is loosely typed: the cases pass the API's answers in part.)
import { test } from "vitest";
import assert from "node:assert/strict";
import * as logic from "./logic";

/* eslint-disable @typescript-eslint/no-explicit-any */
const VL = logic as any;
const ROLES = [
  { id: "both", products: ["oriel", "server"] },
  { id: "operator", products: ["oriel"] },
  { id: "server", products: ["server"] },
  { id: "display", products: ["display"] },
];

test("the first-run steps follow the role; Add or remove products asks no questions", () => {
  assert.deepEqual(VL.stepOrder({ role: "operator" }), ["role", "install", "join", "done"]);
  assert.deepEqual(VL.stepOrder({ role: "display" }), ["role", "install", "join", "done"]);
  // A server sets up its site before the install and joins it during the install.
  assert.deepEqual(VL.stepOrder({ role: "both" }), ["role", "server", "install", "done"]);
  // Add or remove products: the review first, no questions and no joining (the PC keeps its
  // place in its site), whatever the role.
  for (const role of ["operator", "server", "both", "display"]) {
    assert.deepEqual(VL.stepOrder({ manage: true, role }), ["review", "install", "done"], role);
  }
});

test("the server suggested depends on a server being found; the two answers give the role", () => {
  assert.equal(VL.suggestedConn(0), "local");
  assert.equal(VL.suggestedConn(2), "remote");
  assert.equal(VL.roleFor("remote", true), "operator");
  assert.equal(VL.roleFor("remote", false), "display");
  assert.equal(VL.roleFor("local", true), "both");
  assert.equal(VL.roleFor("local", false), "server");
  // Both: a server here too, by the second answer, that joins the site found.
  assert.equal(VL.roleFor("both", true), "both");
  assert.equal(VL.roleFor("both", false), "server");
  assert.equal(VL.siteModeFor("both"), "join");
  assert.equal(VL.siteModeFor("local"), "new");
  assert.equal(VL.siteModeFor("remote"), "new");
  assert.match(VL.doneLine("local"), /server on this PC/);
  assert.match(VL.doneLine("remote"), /another computer/);
  assert.match(VL.doneLine("both"), /site\u2019s other servers/);
});

test("Add or remove products changes one product and keeps the others as they are", () => {
  const products = [
    { key: "oriel", wanted: true, default: false }, // added before
    { key: "server", wanted: true, default: true },
    { key: "codex", wanted: true, default: true },
    { key: "display", wanted: false, default: false },
  ];
  assert.deepEqual(VL.manageOver(products, "server", false), { oriel: true, server: false });
  assert.deepEqual(VL.manageOver(products, "oriel", false), { oriel: false });
  assert.deepEqual(VL.manageOver(undefined, "oriel", true), { oriel: true });
  // The ticks it gives: only the one product changes.
  const { ticked } = VL.ticked(ROLES, "server", VL.siteLibrary({ mode: "new" }), VL.manageOver(products, "server", false));
  assert.deepEqual(ticked, { oriel: true, "site-manager": false, transept: false, cantor: false, server: false, codex: false, display: false });
  // The library this PC's site has: its choice, else its mode's default.
  assert.equal(VL.siteLibrary({ mode: "new" }), "here");
  assert.equal(VL.siteLibrary({ mode: "join" }), "site");
  assert.equal(VL.siteLibrary({ mode: "join", library: "copy" }), "copy");
  assert.equal(VL.siteLibrary(undefined), "here");
});

test("the library follows the site; Codex is ticked with it and never without the server", () => {
  assert.equal(VL.library("new", true), "here");
  assert.equal(VL.library("join", false), "site");
  let { ticked, defaults } = VL.ticked(ROLES, "both", "here", {});
  assert.deepEqual(ticked, { oriel: true, "site-manager": false, transept: false, cantor: false, server: true, codex: true, display: false });
  assert.ok(defaults.has("codex"));
  ({ ticked } = VL.ticked(ROLES, "server", "site", {}));
  assert.deepEqual(ticked, { oriel: false, "site-manager": false, transept: false, cantor: false, server: true, codex: false, display: false });
  // Unticking the server takes Codex with it; a product not available here is never ticked.
  ({ ticked } = VL.ticked(ROLES, "both", "here", { server: false }));
  assert.equal(ticked.codex, false);
  ({ ticked } = VL.ticked(ROLES, "display", "here", {}, ["display"]));
  assert.equal(ticked.display, false);
});

test("only the ticks that differ from the role's defaults are sent", () => {
  const { ticked, defaults } = VL.ticked(ROLES, "operator", "here", { server: true, oriel: true });
  assert.equal(ticked.codex, true);
  // (A server added here keeps the library on this PC, as a new site's does.)
  assert.deepEqual(VL.overrides(ticked, defaults), { server: true, codex: true });
  const d = VL.ticked(ROLES, "operator", "here", {});
  assert.deepEqual(VL.overrides(d.ticked, d.defaults), {});
  // Transept: ticked by no role, sent when the person ticks it.
  const t = VL.ticked(ROLES, "operator", "here", { transept: true });
  assert.equal(t.ticked.transept, true);
  assert.deepEqual(VL.overrides(t.ticked, t.defaults), { transept: true });
  // Cantor: as Transept.
  const c = VL.ticked(ROLES, "operator", "here", { cantor: true });
  assert.equal(c.ticked.cantor, true);
  assert.deepEqual(VL.overrides(c.ticked, c.defaults), { cantor: true });
});

test("a pairing code has six digits", () => {
  assert.equal(VL.codeDigits("482 913"), "482913");
  assert.equal(VL.isJoinToken("IDNJ1-ABCDEF"), true);
  assert.equal(VL.isJoinToken("  idnj1-abcdef\n"), true);
  assert.equal(VL.isJoinToken("192.168.1.20"), false);
  assert.equal(VL.isJoinToken("482 913"), false);
  assert.equal(VL.isJoinToken(null), false);
  assert.deepEqual(VL.codeHelp(""), ["Each code works once and lasts 10 minutes.", false]);
  assert.deepEqual(VL.codeHelp("48"), ["4 more digits", false]);
  assert.deepEqual(VL.codeHelp("48291"), ["1 more digit", false]);
  assert.deepEqual(VL.codeHelp("482-913"), ["Looks good.", true]);
  assert.equal(VL.codeHelp("4829131")[1], false);
});

test("an app the server goes without: waiting for the night, being installed, not installed after all", () => {
  const m = { key: "oriel", product: "vesper-oriel", name: "Oriel", what: "", note: "Oriel isn't installed yet: it is downloaded.", installing: false };
  const run = (phase: string, percent = 0) => ({ products: [{ key: "oriel", name: "Oriel", action: "install", phase, percent }] });
  assert.deepEqual(VL.missingCard(m, run("later"), {}), { state: "Not installed yet", busy: false, pct: 0, note: m.note, failed: false });
  assert.equal(VL.missingCard({ ...m, installing: true }, run("waiting"), { tried: true }).state, "Waiting");
  const down = VL.missingCard({ ...m, installing: true }, run("downloading", 31), { tried: true });
  assert.deepEqual([down.state, down.busy, down.pct, down.failed], ["Downloading 31%", true, 31, false]);
  assert.equal(VL.missingCard(m, run("later"), { tried: true }).failed, true);
});

test("a product's progress in words, with its bar", () => {
  assert.deepEqual(VL.progress({ phase: "downloading", percent: 31 }), { text: "Downloading 31%", pct: 31, bar: "work", failed: false });
  assert.deepEqual(VL.progress({ phase: "failed", percent: 43 }), { text: "Stopped at 43%", pct: 43, bar: "bad", failed: true });
  assert.equal(VL.progress({ phase: "failed", percent: 0 }).text, "Didn't install");
  assert.deepEqual(VL.progress({ phase: "later", percent: 0 }), { text: "Not installed yet", pct: 0, bar: "quiet", failed: false });
  assert.equal(VL.progress({ phase: "stopped", percent: 12 }).text, "Stopped at 12%");
  assert.equal(VL.progress({ phase: "done", action: "install" }).text, "Installed");
  assert.equal(VL.progress({ phase: "done", action: "join" }).text, "Joined");
  assert.equal(VL.progress({ phase: "removed" }).bar, "quiet");
  assert.equal(VL.progress({ phase: "waitingForApproval" }).text, "Waiting for approval");
  assert.equal(VL.progress({ phase: "waiting" }).text, "Waiting");
  assert.equal(VL.progress({ phase: "downloading", percent: 140 }).pct, 100);
});

test("the run's state for the install step", () => {
  assert.equal(VL.runPhase({ state: "applying" }), "run");
  assert.equal(VL.runPhase({ state: "failed" }), "fail");
  assert.equal(VL.runPhase({ state: "cancelled" }), "stopped");
  assert.equal(VL.runPhase({ state: "done" }), "ok");
  assert.equal(VL.runPhase({ state: "idle" }), "ready");
  assert.equal(VL.runPhase(undefined), "ready");
});

test("chosen files pair installers with their signatures", () => {
  const f = (name: string) => ({ name });
  const r = VL.pairSignatures([f("a.deb"), f("a.deb.minisig"), f("b.exe"), f("c.zip.minisig")]);
  assert.deepEqual(r.pairs.map((p: any) => [p.pkg.name, p.sig.name]), [["a.deb", "a.deb.minisig"]]);
  assert.deepEqual(r.unsigned, ["b.exe"]);
  assert.deepEqual(r.stray, ["c.zip.minisig"]);
});

const overview = (over: any = {}): any => ({
  status: { machineName: "Booth PC", platform: "windows-x86_64", products: [{ product: "vesper-oriel", name: "Oriel", state: "running", version: "0.2.0", restarts: 0 }], health: {} },
  available: {},
  kinds: { "vesper-oriel": "dir", "vesper-launcher": "self" },
  channel: { server: "http://192.0.2.10:5555", problem: null },
  setup: { join: { state: "joined", server: "http://192.0.2.10:5555", serverName: "Example Church" } },
  run: { state: "done", products: [] },
  ...over,
});

test("how this PC stands, for the flyout and the window", () => {
  assert.equal(VL.status(null).level, "dead");
  assert.equal(VL.status(null).alert.title, "Your apps are still running");
  assert.deepEqual(VL.status(overview()), { level: "ok", text: "Everything is running · joined Example Church" });
  const crashed = overview();
  crashed.status.products[0] = { ...crashed.status.products[0], state: "failed", restarts: 3 };
  const s = VL.status(crashed);
  assert.equal(s.level, "bad");
  assert.equal(s.alert.title, "Oriel stopped by itself");
  assert.match(s.alert.text, /restarted 3 times/);
  assert.equal(VL.status(overview({ channel: { problem: "connection refused" } })).text, "Can't reach Example Church's server");
  const gone = "the server can't be reached: http://192.0.2.10:5555: connection timed out";
  assert.equal(VL.status(overview({ channel: { problem: gone } })).text, "No response from Example Church - Searching");
  assert.equal(VL.status(overview({ setup: { join: { state: "notJoined", problem: "Removed in Vesper Site Manager." } } })).text, "Not in a site");
  const busy = VL.status(overview({ run: { state: "applying", products: [{ name: "Oriel", phase: "downloading", percent: 60 }] } }));
  assert.deepEqual([busy.level, busy.text, busy.pct], ["work", "Downloading Oriel… 60%", 60]);
  assert.equal(VL.status(overview({ available: { "vesper-oriel": "0.2.1" } })).text, "1 update ready · joined Example Church");
  // The PC's link to its site: not up, up, and paired before it existed.
  const link = { proxy: "http://127.0.0.1:5559", enrolled: true, connected: false, pairAgain: false };
  assert.deepEqual(VL.status(overview({ link })), { level: "work", text: "Connecting to Example Church…" });
  assert.equal(VL.status(overview({ link: { ...link, connected: true } })).level, "ok");
  const again = VL.status(overview({ link: { enrolled: false, connected: false, pairAgain: true } }));
  assert.equal(again.level, "bad");
  assert.equal(again.alert.title, "Pair this PC again");
});

test("health bars, OS names, apps and tiles", () => {
  assert.deepEqual(VL.health({ cpuPercent: 9.4, memoryTotal: 100, memoryAvailable: 59, diskTotal: 200, diskFree: 124 }), [["CPU", 9], ["Memory", 41], ["Disk", 38]]);
  assert.deepEqual(VL.health({}), []);
  assert.equal(VL.osName("windows-x86_64"), "Windows");
  assert.equal(VL.osName("linux-x86_64"), "Linux");
  assert.equal(VL.isApp(overview(), "vesper-oriel"), true);
  assert.equal(VL.isApp(overview(), "vesper-launcher"), false);
  assert.deepEqual(VL.tile("vesper-oriel", "Oriel"), ["O", "#6E5CE6"]);
  assert.deepEqual(VL.tile("other", "zeta"), ["Z", "#3A3D46"]);
  assert.equal(VL.mb(310 * (1 << 20)), "310 MB");
  assert.equal(VL.mb(1), "1 MB");
});

test("sites found are listed by the site's name, else by the host", () => {
  const v = VL.sitesFound([
    { name: "BOOTH-SERVER", site: "Example Church", host: "192.0.2.10", url: "http://192.0.2.10:5555" },
    { name: "HALL-SERVER", site: null, host: "hall-server.local", url: "http://hall-server.local:5555" },
  ]);
  assert.deepEqual(v.map((s: any) => [s.name, s.host]), [["Example Church", "192.0.2.10"], ["hall-server.local", "hall-server.local"]]);
  assert.deepEqual(VL.sitesFound(undefined), []);
});

test("codes read in two halves; a name for this PC is checked like the Launcher checks it", () => {
  assert.equal(VL.spaced("482913"), "482 913");
  assert.equal(VL.spaced("7F3A92"), "7F3 A92");
  assert.equal(VL.spaced(" 482 913 "), "482 913");
  assert.equal(VL.spaced("12345"), "12345");
  assert.equal(VL.pcNameProblem(" Booth PC "), "");
  assert.equal(VL.pcNameProblem("   "), "Give this PC a name.");
  assert.equal(VL.pcNameProblem("x".repeat(61)), "At most 60 characters.");
  assert.equal(VL.pcNameProblem("é".repeat(60)), "");
  assert.equal(VL.pcNameProblem("a\tb"), "No line breaks or tabs.");
});

test("a check for updates says what it found", () => {
  const names = { vesper: "Vesper server" };
  assert.equal(VL.checkWords(null), "");
  assert.equal(VL.checkWords({ found: {} }), "Everything is up to date.");
  assert.equal(VL.checkWords({ found: { vesper: "0.4.0" } }, names), "Vesper server 0.4.0 is ready. Open the Launcher to update.");
  assert.equal(VL.checkWords({ found: { vesper: "0.4.0", "vesper-oriel": "0.4.0" } }, names), "Vesper server 0.4.0, vesper-oriel 0.4.0 are ready. Open the Launcher to update.");
  assert.equal(VL.checkWords({ found: {}, problem: "GitHub didn't answer" }), "Couldn't check: GitHub didn't answer");
  assert.equal(VL.UPDATE_CHOICES.map(([id]: any) => id).join(), "ask,nightly,asSoon");
  assert.equal(VL.checkedAt(""), "");
  assert.match(VL.checkedAt("2026-03-01T06:00:00Z"), /^checked at /);
});

test("the setup is a first-run helper; a PC an earlier Launcher set up isn't asked (R11 B4-1)", () => {
  const ov = (firstRun: boolean) => ({ setup: { firstRun } });
  // The first run opens the setup, also one left before its end with a role chosen.
  assert.equal(VL.setupOpensItself({ role: null, roleChosen: false }, ov(true)), true);
  assert.equal(VL.setupOpensItself({ role: "both", roleChosen: true }, ov(true)), true);
  // After the first run, never; an earlier Launcher's roles (a role not chosen here): never.
  assert.equal(VL.setupOpensItself({ role: "both", roleChosen: true }, ov(false)), false);
  assert.equal(VL.setupOpensItself({ role: "both", roleChosen: false }, ov(true)), false);
  assert.equal(VL.setupOpensItself({ role: "server", roleChosen: false }, ov(false)), false);
  // Not before this PC is read.
  assert.equal(VL.setupOpensItself(null, ov(true)), false);
  // Add or remove products has its review on any PC, also one an earlier Launcher set up.
  assert.ok(VL.stepOrder({ manage: true, role: "both" }).includes("review"));
});

test("the server on this PC is never a site found (R11 B4-1)", () => {
  const own = { name: "BOOTH-SERVER", site: "Example Church", host: "192.0.2.10", here: true };
  const other = { name: "HALL-SERVER", site: null, host: "hall-server.local", here: false };
  assert.deepEqual(VL.sitesFound([own, other]).map((s: any) => s.name), ["hall-server.local"]);
  // Only its own server on the network: no server found elsewhere, so "On this PC" is suggested, no join.
  assert.equal(VL.suggestedConn(VL.sitesFound([own]).length), "local");
});

test("the release channel: two choices, a hint that says where it applies", () => {
  assert.deepEqual(VL.RELEASE_CHOICES.map(([id]: any) => id), ["stable", "beta"]);
  assert.equal(VL.RELEASE_CHOICES[1][1], "Beta (pre-releases)");
  const plain = VL.releaseChannelHint({ channel: "stable", from: "config" }, null);
  assert.match(plain, /doesn't downgrade/);
  assert.doesNotMatch(plain, /installed from a beta release|Vesper Site Manager › Devices/);
  // A beta release's Launcher starts on beta: said so until someone chooses here.
  assert.match(VL.releaseChannelHint({ channel: "beta", from: "config" }, null), /installed from a beta release/);
  assert.doesNotMatch(VL.releaseChannelHint({ channel: "beta", from: "settings" }, null), /installed from a beta release/);
  // In a site, the site's server picks what comes into its channel.
  assert.match(VL.releaseChannelHint({ channel: "stable", from: "settings" }, "Example Church"), /In Example Church, .*Vesper Site Manager › Devices/);
  assert.match(VL.releaseChannelHint(undefined, null), /Beta gets new features earlier/);
});

test("This PC lists the IDN Node's remembered sites, the active one first", () => {
  assert.equal(VL.idnSites(null), null);
  assert.equal(VL.idnSites({ sites: [] }), null);
  const v = VL.idnSites({
    program: "Vesper Mosaic",
    sites: [
      { name: "Chapel", active: false, found: false, joined: true },
      { name: "Main Campus", active: true, found: true, joined: true },
      { name: "", id: "00112233aabbccdd", active: false, found: true, joined: true, revoked: true },
      { name: "Hall", active: false, found: true, joined: false },
    ],
    notice: { kind: "switched", site: "Main Campus", from: "Chapel", auto: true, text: "", at: 1 },
  });
  assert.equal(v.active, "Main Campus");
  assert.deepEqual(v.others, [
    { name: "Chapel", how: "Not on this network now", bad: false },
    { name: "00112233aabbccdd", how: "Removed this PC", bad: true },
    { name: "Hall", how: "Waiting to join", bad: false },
  ]);
  assert.deepEqual(v.notice, { text: "Switched to Main Campus by itself (Chapel was out of reach)", bad: true });
  assert.deepEqual(VL.idnSites({ sites: [{ name: "A", active: true }], notice: { kind: "revoked", site: "Old Hall" } }).notice, { text: "Old Hall removed this PC", bad: true });
  assert.equal(VL.idnSites({ sites: [{ name: "A", active: false, joined: true }] }).active, null);
});

test("the setup can be closed except on a first run; an upgraded PC is never held in it (R12 B4-2)", () => {
  const ov = (firstRun: boolean) => ({ setup: { firstRun } });
  // A first run is seen through.
  assert.equal(VL.setupClosable({ role: null, roleChosen: false }, ov(true), false), false);
  assert.equal(VL.setupClosable({ role: "both", roleChosen: true }, ov(true), false), false);
  // After it, in Add or remove products, and on a PC an earlier Launcher set up: Close.
  assert.equal(VL.setupClosable({ role: "both", roleChosen: true }, ov(false), false), true);
  assert.equal(VL.setupClosable({ role: "operator", roleChosen: true }, ov(true), true), true);
  assert.equal(VL.setupClosable({ role: "operator", roleChosen: false }, ov(true), false), true);
  assert.equal(VL.setupClosable(null, ov(true), false), false);
});

test("Add app installs the version of this PC's release channel (R12 B4-3)", () => {
  const both = { stable: "0.3.2", beta: "0.4.0-beta1" };
  assert.deepEqual(VL.addVersion(both, "stable"), { version: "0.3.2", beta: false });
  assert.deepEqual(VL.addVersion(both, "beta"), { version: "0.4.0-beta1", beta: true });
  // No beta newer than the stable one: the stable one on Beta too.
  assert.deepEqual(VL.addVersion({ stable: "0.3.2" }, "beta"), { version: "0.3.2", beta: false });
  // Only a beta: offered on Beta, not installed on Stable.
  assert.deepEqual(VL.addVersion({ beta: "0.5.0-beta1" }, "beta"), { version: "0.5.0-beta1", beta: true });
  assert.equal(VL.addVersion({ beta: "0.5.0-beta1" }, "stable"), null);
  assert.equal(VL.addVersion({ beta: "0.5.0-beta1" }, undefined), null);
});

test("an app the Launcher installs but doesn't run (Oriel) shows Installed: no Start, Stop, crash panel or Logs", () => {
  const oriel = { product: "vesper-oriel", name: "Oriel", state: "installed", version: "0.4.1", restarts: 0 };
  const server = { product: "vesper", name: "Vesper server", state: "running", version: "0.4.1", restarts: 0 };
  const ov = overview({
    status: { machineName: "Booth PC", platform: "windows-x86_64", products: [oriel, server], health: {} },
    kinds: { "vesper-oriel": "package", vesper: "nsis", "vesper-launcher": "self" },
    hasLog: { "vesper-oriel": false, vesper: true },
  });
  assert.deepEqual(VL.productState(oriel), ["Installed", "off"]);
  assert.deepEqual(VL.productState({ state: "unknown" }), ["Unknown state", "off"]);
  assert.equal(VL.installedOnly(ov, "vesper-oriel"), true);
  assert.equal(VL.installedOnly(ov, "vesper"), false);
  assert.deepEqual(VL.card(ov, oriel), { crashed: false, start: false, stop: false, logs: false, note: "Open it from the Start menu" });
  const linux = { ...ov, status: { ...ov.status, platform: "linux-x86_64" } };
  assert.equal(VL.card(linux, oriel).note, "Open it from the app menu");
  // With its own Open button it needs no words; while it is updated it isn't "Not installed".
  assert.equal(VL.card(ov, oriel, true).note, "");
  assert.equal(VL.card(ov, { ...oriel, state: "updating" }).note, "");
  // Even a state from an older Launcher (`failed`, restarted) never shows the crash panel or Start.
  const old = VL.card(ov, { ...oriel, state: "failed", restarts: 2 });
  assert.deepEqual([old.crashed, old.start, old.stop], [false, false, false]);
  // Not installed any more (removed by hand): no way to open it.
  assert.equal(VL.card(ov, { ...oriel, state: "stopped" }).note, "Not installed");
  // A service keeps its Stop, Logs and crash panel.
  assert.deepEqual(VL.card(ov, server), { crashed: false, start: false, stop: true, logs: true, note: "Running" });
  const down = VL.card(ov, { ...server, state: "failed", restarts: 3 });
  assert.deepEqual([down.crashed, down.start, down.logs, down.note], [true, false, true, "Not running"]);
  assert.equal(VL.card(ov, { ...server, state: "stopped" }).start, true);
  // An older Launcher without `hasLog`: an installed-only app has no log, the rest do.
  const noMap = { ...ov, hasLog: undefined };
  assert.equal(VL.hasLog(noMap, "vesper-oriel"), false);
  assert.equal(VL.hasLog(noMap, "vesper"), true);
  // The flyout's line for the PC: Oriel installed is all good, not "stopped by itself".
  assert.deepEqual(VL.status(overview({ status: { ...ov.status, products: [oriel] }, kinds: ov.kinds })), { level: "ok", text: "All good · joined Example Church" });
});

test("Site settings: this PC's server or the site's, in Site Manager or the browser; none without a site", () => {
  const oriel = { product: "vesper-oriel", name: "Oriel", state: "installed", version: "0.2.0" };
  const manager = { product: "vesper-site-manager", name: "Site Manager", state: "installed", version: "0.1.0" };
  const server = { product: "vesper", name: "Vesper server", state: "running", version: "0.2.0" };
  const with_ = (products: any[], over: any = {}) => overview({ status: { ...overview().status, products }, ...over });
  // A PC joined to a site, Site Manager installed: that, at the site's server.
  const op = VL.siteSettings(with_([oriel, manager]));
  assert.deepEqual([op.server, op.here, op.app, op.href, op.open], [
    "192.0.2.10:5555", false, true, "vesper-site-manager://open?server=192.0.2.10%3A5555", "vesper-site-manager://open?server=192.0.2.10%3A5555",
  ]);
  assert.equal(op.where, "Opens in Site Manager");
  // In the tray, the tray app opens it.
  assert.equal(VL.siteSettings(with_([manager]), true).open, "/tray/do/open-url?u=" + encodeURIComponent("vesper-site-manager://open?server=192.0.2.10%3A5555"));
  // Both on this PC: this PC's server, even when the channel names another.
  const both = VL.siteSettings(with_([manager, server]));
  assert.deepEqual([both.server, both.here, both.href], ["127.0.0.1:5555", true, "vesper-site-manager://open?server=127.0.0.1%3A5555"]);
  // A server without Site Manager (or not joined: it is its own site): the browser, on this PC.
  const srv = VL.siteSettings(with_([server], { channel: { server: null }, setup: { join: { state: "notJoined" } } }));
  assert.deepEqual([srv.href, srv.open, srv.where], ["http://127.0.0.1:5555/admin/", "http://127.0.0.1:5555/admin/", "Opens in the browser"]);
  assert.equal(VL.siteSettings(with_([server]), true).open, "/tray/do/open-url?u=" + encodeURIComponent("http://127.0.0.1:5555/admin/"));
  // A display box joined to a site (no Site Manager): the site's server, in the browser.
  const display = { product: "vesper-mosaic-display", name: "Mosaic", state: "running", version: "0.2.0" };
  assert.equal(VL.siteSettings(with_([display])).href, "http://192.0.2.10:5555/admin/");
  // Site Manager listed but not installed (no version): the browser.
  assert.equal(VL.siteSettings(with_([{ ...manager, version: null, state: "stopped" }])).app, false);
  // Oriel alone doesn't manage the site: the browser.
  assert.equal(VL.siteSettings(with_([oriel])).href, "http://192.0.2.10:5555/admin/");
  // Joined but the channel isn't known yet: the join's server; its port when it has one.
  assert.equal(VL.siteSettings(with_([oriel], { channel: { server: null }, setup: { join: { state: "joined", server: "http://booth-server.local:6000" } } })).server, "booth-server.local:6000");
  // No site: not joined (or only waiting for approval) and no server here.
  assert.equal(VL.siteSettings(with_([oriel], { channel: { server: null }, setup: { join: { state: "notJoined" } } })), null);
  assert.equal(VL.siteSettings(with_([oriel], { channel: { server: null }, setup: { join: { state: "waiting", server: "http://192.0.2.10:5555" } } })), null);
  // Left the site, its channel not forgotten yet: no site either.
  assert.equal(VL.siteSettings(with_([oriel], { setup: { join: { state: "notJoined" } } })), null);
  assert.equal(VL.siteSettings(null), null);
});

test("server addresses as host:port", () => {
  assert.equal(VL.hostPort("http://192.0.2.10:5555"), "192.0.2.10:5555");
  assert.equal(VL.hostPort("http://192.0.2.10"), "192.0.2.10:5555");
  assert.equal(VL.hostPort("booth-server"), "booth-server:5555");
  assert.equal(VL.hostPort("192.0.2.10:6000"), "192.0.2.10:6000");
  assert.equal(VL.hostPort("http://[fd00::10]:5555"), "[fd00::10]:5555");
  assert.equal(VL.hostPort(""), null);
  assert.equal(VL.hostPort(null), null);
});

test("updateSource: where updates come from and when that source last looked; up to date as of", () => {
  const now = Date.parse("2026-03-01T12:00:00Z");
  const joined = { state: "joined", serverName: "Main Hall", server: "http://192.0.2.10:5555" };
  const base = { available: {}, setup: { join: joined }, lastCheck: { at: "2026-03-01T11:59:30Z" } };
  // The site's server, which last checked GitHub two hours ago.
  let s = logic.updateSource({ ...base, channel: { github: { enabled: true, lastCheck: "2026-03-01T10:00:00Z", intervalHours: 6 } } } as any, now)!;
  assert.equal(s.from, "Updates come from Main Hall's server; it last checked GitHub 2 h ago (every 6 h). An admin can check now in Vesper Site Manager ▸ Devices.");
  assert.match(s.upToDate, /^Up to date as of .+\.$/);
  // Not checked yet; checking turned off there.
  s = logic.updateSource({ ...base, channel: { github: { enabled: true, intervalHours: 6 } } } as any, now)!;
  assert.match(s.from, /it hasn't checked GitHub yet \(every 6 h\)/);
  s = logic.updateSource({ ...base, channel: { github: { enabled: false, intervalHours: 6 } } } as any, now)!;
  assert.match(s.from, /doesn't check GitHub now/);
  // A server that doesn't say: when the Launcher last heard from it.
  s = logic.updateSource({ ...base, channel: { lastReached: "2026-03-01T11:55:00Z" } } as any, now)!;
  assert.equal(s.from, "Updates come from Main Hall's server (last heard from 5 min ago).");
  // An update waiting: no "up to date".
  s = logic.updateSource({ ...base, available: { vesper: "0.6.0" }, channel: {} } as any, now)!;
  assert.equal(s.upToDate, "");
  // No church server: GitHub directly.
  s = logic.updateSource(
    { available: {}, setup: { join: { state: "notJoined" } }, channel: {}, github: { direct: true, status: { lastCheck: "2026-03-01T09:00:00Z" } } } as any,
    now,
  )!;
  assert.equal(s.from, "Checking GitHub directly (last check 3 h ago).");
  assert.match(s.upToDate, /^Up to date as of /);
  s = logic.updateSource({ available: {}, setup: { join: { state: "notJoined" } }, channel: {}, github: { direct: true, status: {} } } as any, now)!;
  assert.equal(s.from, "Checking GitHub directly (not checked yet).");
  assert.equal(s.upToDate, "");
  // Neither: nothing to say.
  assert.equal(logic.updateSource({ available: {}, setup: { join: { state: "notJoined" } }, channel: {}, github: { direct: false } } as any, now), null);
});

test("the Leaving card: none outside a site, Leave in one, and on the site's own PC why it can't leave", async () => {
  const { LauncherError } = await import("./api");
  const joined = { state: "joined", server: "http://192.0.2.10:5555", serverName: "Example Church" };
  assert.equal(logic.leaveCard(null), null);
  assert.equal(logic.leaveCard({ setup: { join: { state: "notJoined" } } }), null);
  assert.equal(logic.leaveCard({ setup: { join: { state: "waiting", serverName: "Example Church" } } }), null);
  const leave = logic.leaveCard({ setup: { join: joined }, siteHere: null });
  assert.equal(leave?.kind, "leave");
  assert.equal(leave?.title, "Leave Example Church");
  // The site's own name goes before its server's.
  assert.equal(logic.leaveCard({ setup: { join: { ...joined, siteName: "Example Chapel" } }, siteHere: null })?.title, "Leave Example Chapel");
  const here = logic.leaveCard({ setup: { join: joined }, siteHere: { siteName: "Example Church", serverName: "BOOTH-SERVER" } });
  assert.equal(here?.kind, "here");
  assert.equal(here?.title, "Example Church runs on this PC");
  assert.match(here!.text, /can't leave it: it would join again by itself/);
  assert.match(here!.text, /remove the Vesper server from this PC \(Add or remove products, on the Products tab\)/);
  assert.match(here!.text, /“Join that site” in Vesper Site Manager ▸ Security/);

  // The PC's link: pair again (paired before the link), connecting, connected; nothing outside a site.
  assert.equal(logic.linkLine({ setup: { join: { state: "notJoined" } }, link: { enrolled: false, connected: false, pairAgain: true } }), null);
  const again = logic.linkLine({ setup: { join: joined }, link: { enrolled: false, connected: false, pairAgain: true, site: "Example Church" } });
  assert.equal(again?.kind, "again");
  assert.match(again!.text, /^Pair this PC again to connect: it was paired with Example Church before the site's link existed/);
  const waiting = logic.linkLine({ setup: { join: joined }, link: { proxy: "http://127.0.0.1:5559", enrolled: true, connected: false, pairAgain: false, error: "no route" } });
  assert.equal(waiting?.kind, "waiting");
  assert.match(waiting!.text, /no route/);
  const up = logic.linkLine({ setup: { join: joined }, link: { proxy: "http://127.0.0.1:5559", enrolled: true, connected: true, transport: "quic", pairAgain: false, site: "Example Church" } });
  assert.equal(up?.kind, "ok");
  assert.match(up!.text, /^Connected to Example Church \(QUIC\)/);

  // A refused leave says what Oriel says for 409 siteRunHere; other refusals as they are.
  const site = { siteName: "Example Church", serverName: "BOOTH-SERVER" };
  const refused = new LauncherError("the Launcher's words", 409, "siteRunHere", { error: { code: "siteRunHere" }, site });
  assert.equal(
    logic.errorWords(refused),
    "BOOTH-SERVER runs the site “Example Church” itself, so there is no other server's site to leave. To make it part of another server's site, use “Join that site” under This server in Vesper Site Manager ▸ Security (this site's other machines leave or are removed first).",
  );
  assert.equal(logic.errorWords(new LauncherError("the Launcher's words", 409, "siteRunHere", {})), "the Launcher's words");
  assert.equal(logic.errorWords(new LauncherError("something else", 409, "conflict")), "something else");
  assert.equal(logic.errorWords("plain"), "plain");
});

test("the site's Local control of updates: on unless the Launcher says off", () => {
  assert.equal(logic.localUpdates(null), true);
  assert.equal(logic.localUpdates({}), true);
  assert.equal(logic.localUpdates({ localUpdates: true }), true);
  assert.equal(logic.localUpdates({ localUpdates: false }), false);
  const names = { vesper: "Vesper server" };
  assert.equal(VL.checkWords({ found: { vesper: "0.4.0" } }, names, true), "Vesper server 0.4.0 is ready. The site starts updates on this PC from Vesper Site Manager.");
  const p = { product: "vesper", state: "running", version: "0.3.0" };
  assert.equal(VL.card({ available: { vesper: "0.4.0" } }, p).note, "Version 0.4.0 is ready.");
  assert.equal(VL.card({ available: { vesper: "0.4.0" }, localUpdates: false }, p).note, "Version 0.4.0 is ready; the site starts the update.");
});

test("Launch: an installed app with a window, in the tray app's window; not while it is updated; its failure in words", () => {
  const oriel = { product: "vesper-oriel", name: "Vesper Oriel", state: "installed" };
  const ov = { programs: { "vesper-oriel": "/usr/bin/vesper-oriel" }, opened: {} };
  assert.deepEqual(logic.openApp(ov, oriel, true), { show: true, label: "Launch", disabled: "", problem: "" });
  // In a browser there is no tray app to start it.
  assert.equal(logic.openApp(ov, oriel, false).show, false);
  // Not installed (no program named): no Open.
  assert.equal(logic.openApp({ programs: {} }, oriel, true).show, false);
  assert.equal(logic.openApp(ov, { ...oriel, state: "updating" }, true).disabled, "Vesper Oriel is being updated: open it when the update is done.");
  assert.match(logic.openApp(ov, oriel, true, true).disabled, /being updated/);
  const failed = { ...ov, opened: { "vesper-oriel": { at: "2026-12-17T10:00:00Z", problem: "it closed as it started (exit status: 1)" } } };
  assert.equal(logic.openApp(failed, oriel, true).problem, "Vesper Oriel didn't open: it closed as it started (exit status: 1).");
  assert.equal(logic.openApp({ ...failed, opened: { "vesper-oriel": { at: "2026-12-17T10:01:00Z" } } }, oriel, true).problem, "");
});

test("an app open in this session: Launch when closed, Open when open; updating, its button waits", () => {
  const oriel = { product: "vesper-oriel", name: "Vesper Oriel", state: "installed" };
  const ov = { programs: { "vesper-oriel": "/usr/bin/vesper-oriel" }, opened: {} };
  const tray = ["vesper-oriel"];
  // Installed, not open in this session.
  assert.equal(logic.isOpen(tray, "vesper-transept"), false);
  assert.equal(logic.isOpen(null, "vesper-oriel"), false);
  assert.equal(logic.openApp(ov, oriel, true, false, false).label, "Launch");
  // Open: the button brings its window to the front.
  assert.equal(logic.isOpen(tray, "vesper-oriel"), true);
  assert.deepEqual(logic.openApp(ov, oriel, true, false, true), { show: true, label: "Open", disabled: "", problem: "" });
  // Updating while open: the button waits.
  const updating = { ...oriel, state: "updating" };
  const u = logic.openApp(ov, updating, true, false, true);
  assert.equal(u.label, "Open");
  assert.match(u.disabled, /being updated/);
  // Waiting to update while open (it is open: that is why it waits).
  const waiting = { ...oriel, state: "needsClose", waiting: { closing: false } };
  assert.deepEqual(logic.openApp(ov, waiting, true, false, true), { show: true, label: "Open", disabled: "", problem: "" });
  // Closing to update: no button to press.
  const closing = { ...waiting, waiting: { closing: true } };
  assert.match(logic.openApp(ov, closing, true, false, true).disabled, /Closing Vesper Oriel to update/);
  // The card's own work in progress while open: its button waits.
  assert.match(logic.openApp(ov, oriel, true, true, true).disabled, /being updated/);
});

test("an app's update waiting until it is closed: the window's question, the card's line and the flyout's status", () => {
  const waiting = { to: "0.5.8", since: "2026-12-18T10:00:00Z", later: false, closing: false, asking: false };
  const oriel = { product: "vesper-oriel", name: "Vesper Oriel", state: "needsClose", version: "0.5.7", restarts: 0, waiting };
  const ov = overview({ status: { machineName: "Booth PC", platform: "windows-x86_64", products: [oriel], health: {} }, kinds: { "vesper-oriel": "package" }, available: { "vesper-oriel": "0.5.8" } });
  assert.deepEqual(logic.productState(oriel), ["Waiting to update", "work"]);
  assert.deepEqual(logic.waitingAsk(ov), {
    product: "vesper-oriel",
    title: "Vesper Oriel is open. Close it and update now?",
    text: "Version 0.5.8 is ready. Vesper Oriel closes, updates and opens again by itself.",
  });
  assert.equal(VL.card(ov, oriel).note, "Vesper Oriel is open on Booth PC. Close it to update.");
  assert.equal(logic.waitingLine({ name: "Cantor | Live", waiting: { ...waiting, closing: true } }, "Booth PC"), "Closing Vesper Cantor | Live to update…");
  assert.equal(logic.status(ov).text, "Vesper Oriel is open: close it to update");
  // Not asked again after "Later", while it closes, or while Oriel asks itself.
  for (const w of [{ later: true }, { closing: true }, { asking: true }]) {
    const o = overview({ ...ov, status: { ...ov.status, products: [{ ...oriel, waiting: { ...waiting, ...w } }] } });
    assert.equal(logic.waitingAsk(o), null, JSON.stringify(w));
  }
  // "Later": the card still says why it waits; the flyout doesn't.
  const later = overview({ ...ov, status: { ...ov.status, products: [{ ...oriel, waiting: { ...waiting, later: true } }] } });
  assert.equal(VL.card(later, later.status.products[0]).note, "Vesper Oriel is open on Booth PC. Close it to update.");
  assert.notEqual(logic.status(later).text, "Vesper Oriel is open: close it to update");
  assert.equal(logic.waitingAsk(overview({})), null);
});

test("Open waits while an app closes for its update", () => {
  const ov = { programs: { "vesper-oriel": "C:\\Program Files\\Vesper Oriel\\vesper-oriel.exe" } };
  const p = { product: "vesper-oriel", name: "Vesper Oriel", state: "needsClose", waiting: { closing: false } };
  assert.equal(logic.openApp(ov, p, true).disabled, "");
  assert.equal(logic.openApp(ov, { ...p, waiting: { closing: true } }, true).disabled, "Closing Vesper Oriel to update: it opens again by itself.");
});
