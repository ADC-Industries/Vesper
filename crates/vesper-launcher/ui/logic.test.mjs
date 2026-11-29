// Unit tests of the Launcher screens' logic (ui/logic.js): `node --test crates/vesper-launcher/ui/`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const VL = createRequire(import.meta.url)("./logic.js");
const ROLES = [
  { id: "both", products: ["oriel", "server"] },
  { id: "operator", products: ["oriel"] },
  { id: "server", products: ["server"] },
  { id: "display", products: ["display"] },
];

test("the steps follow the role and whether the PC is being changed", () => {
  assert.deepEqual(VL.stepOrder({ change: false, role: "operator" }), ["role", "install", "join", "done"]);
  assert.deepEqual(VL.stepOrder({ change: false, role: "display" }), ["role", "install", "join", "done"]);
  // A server sets up its site before the install and joins it during the install.
  assert.deepEqual(VL.stepOrder({ change: false, role: "both" }), ["role", "server", "install", "done"]);
  // Changing: a review first, no joining (the PC keeps its place in its site).
  assert.deepEqual(VL.stepOrder({ change: true, role: "operator" }), ["role", "review", "install", "done"]);
  assert.deepEqual(VL.stepOrder({ change: true, role: "server" }), ["role", "server", "review", "install", "done"]);
});

test("the role suggested without answers depends on a site being found", () => {
  assert.equal(VL.recommendWithout(0), "both");
  assert.equal(VL.recommendWithout(2), "operator");
});

test("the library follows the site; Codex is ticked with it and never without the server", () => {
  assert.equal(VL.library("new", true), "here");
  assert.equal(VL.library("join", false), "site");
  let { ticked, defaults } = VL.ticked(ROLES, "both", "here", {});
  assert.deepEqual(ticked, { oriel: true, server: true, codex: true, display: false });
  assert.ok(defaults.has("codex"));
  ({ ticked } = VL.ticked(ROLES, "server", "site", {}));
  assert.deepEqual(ticked, { oriel: false, server: true, codex: false, display: false });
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
});

test("a pairing code has six digits", () => {
  assert.equal(VL.codeDigits("482 913"), "482913");
  assert.deepEqual(VL.codeHelp(""), ["Each code works once and lasts 10 minutes.", false]);
  assert.deepEqual(VL.codeHelp("48"), ["4 more digits", false]);
  assert.deepEqual(VL.codeHelp("48291"), ["1 more digit", false]);
  assert.deepEqual(VL.codeHelp("482-913"), ["Looks good.", true]);
  assert.equal(VL.codeHelp("4829131")[1], false);
});

test("a product's progress in words, with its bar", () => {
  assert.deepEqual(VL.progress({ phase: "downloading", percent: 31 }), { text: "Downloading 31%", pct: 31, bar: "work", failed: false });
  assert.deepEqual(VL.progress({ phase: "failed", percent: 43 }), { text: "Stopped at 43%", pct: 43, bar: "bad", failed: true });
  assert.equal(VL.progress({ phase: "failed", percent: 0 }).text, "Didn't install");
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
  const f = (name) => ({ name });
  const r = VL.pairSignatures([f("a.deb"), f("a.deb.minisig"), f("b.exe"), f("c.zip.minisig")]);
  assert.deepEqual(r.pairs.map((p) => [p.pkg.name, p.sig.name]), [["a.deb", "a.deb.minisig"]]);
  assert.deepEqual(r.unsigned, ["b.exe"]);
  assert.deepEqual(r.stray, ["c.zip.minisig"]);
});

const overview = (over = {}) => ({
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
  assert.equal(VL.status(overview({ setup: { join: { state: "notJoined", problem: "Removed in Oriel." } } })).text, "Not in a site");
  const busy = VL.status(overview({ run: { state: "applying", products: [{ name: "Oriel", phase: "downloading", percent: 60 }] } }));
  assert.deepEqual([busy.level, busy.text, busy.pct], ["work", "Downloading Oriel… 60%", 60]);
  assert.equal(VL.status(overview({ available: { "vesper-oriel": "0.2.1" } })).text, "1 update ready · joined Example Church");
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
  assert.deepEqual(v.map((s) => [s.name, s.host]), [["Example Church", "192.0.2.10"], ["hall-server.local", "hall-server.local"]]);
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
  assert.equal(VL.UPDATE_CHOICES.map(([id]) => id).join(), "ask,nightly,asSoon");
  assert.equal(VL.checkedAt(""), "");
  assert.match(VL.checkedAt("2026-03-01T06:00:00Z"), /^checked at /);
});

test("a PC with a role is changed, also one set up by an earlier Launcher (R11 B4-1)", () => {
  const ov = (firstRun) => ({ setup: { firstRun } });
  // An earlier Launcher's roles are shown as a role not chosen here: still a change, with its review.
  assert.equal(VL.isChange({ role: "both", roleChosen: false }, ov(false)), true);
  assert.equal(VL.isChange({ role: "server", roleChosen: true }, ov(false)), true);
  // No role yet, or the first run: the first-time setup.
  assert.equal(VL.isChange({ role: null, roleChosen: false }, ov(false)), false);
  assert.equal(VL.isChange({ role: "both", roleChosen: true }, ov(true)), false);
  assert.equal(VL.isChange(null, ov(false)), false);
  // "Add or remove products" asks for the review step: it is there for a legacy server.
  assert.ok(VL.stepOrder({ change: VL.isChange({ role: "both", roleChosen: false }, ov(false)), role: "both" }).includes("review"));
});

test("the server on this PC is never a site found (R11 B4-1)", () => {
  const own = { name: "BOOTH-SERVER", site: "Example Church", host: "192.0.2.10", here: true };
  const other = { name: "HALL-SERVER", site: null, host: "hall-server.local", here: false };
  assert.deepEqual(VL.sitesFound([own, other]).map((s) => s.name), ["hall-server.local"]);
  // Only its own server on the network: no site found, so no Operator station suggested, no join.
  assert.equal(VL.recommendWithout(VL.sitesFound([own]).length), "both");
});

test("the release channel: two choices, a hint that says where it applies", () => {
  assert.deepEqual(VL.RELEASE_CHOICES.map(([id]) => id), ["stable", "beta"]);
  assert.equal(VL.RELEASE_CHOICES[1][1], "Beta (pre-releases)");
  const plain = VL.releaseChannelHint({ channel: "stable", from: "config" }, null);
  assert.match(plain, /doesn't downgrade/);
  assert.doesNotMatch(plain, /installed from a beta release|Site › Updates/);
  // A beta release's Launcher starts on beta: said so until someone chooses here.
  assert.match(VL.releaseChannelHint({ channel: "beta", from: "config" }, null), /installed from a beta release/);
  assert.doesNotMatch(VL.releaseChannelHint({ channel: "beta", from: "settings" }, null), /installed from a beta release/);
  // In a site, the site's server picks what comes into its channel.
  assert.match(VL.releaseChannelHint({ channel: "stable", from: "settings" }, "Example Church"), /In Example Church, .*Oriel › Site › Updates/);
  assert.match(VL.releaseChannelHint(undefined, null), /Beta gets new features earlier/);
});
