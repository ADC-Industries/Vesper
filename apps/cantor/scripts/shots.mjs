// Screenshots of Cantor's screens against Oriel's stub server (apps/oriel/test/stub/, with
// Cantor's routes from test/stub/cantor.mjs), for design reviews.
//
//   npm run shots [-- <output folder>]
//
// Linux only for now: it drives the headless Chromium shell that Playwright installed on the
// build machine. Set CANTOR_CHROMIUM (or ORIEL_CHROMIUM) to another Chromium / Chrome binary.
//
// - Builds `dist/` first unless CANTOR_SHOTS_NO_BUILD=1.
// - Output folder: the first argument, else CANTOR_SHOTS_DIR, else <tmp>/cantor-shots. The PNGs
//   are never committed.
// - At 1920×1080 and 1366×768: connect (no server answering), pairing, the Console (a synthetic
//   desk, test/stub/cantorDesk.mjs, with live meters through a routed meters socket: the main
//   mix, sends on faders, a solo, a custom layer, the DCAs, the Effects and Matrix tabs, mute
//   groups, Talk held, the phones panel; the selected channel's rack with the RTA; the channel
//   window's tabs, an EQ point dragged, the presets menu, a preset saved; recall safes, also in
//   the snapshot menu; an operator's channel window; the bus editor: Main's EQ and dynamics, its
//   graphic EQ, the matrix contents screen and a matrix's Contents tab; an aux with Loudness on;
//   the FX rack: a reverb, its sends to mixes, a delay with tap tempo, a plugin on an FX bus; the
//   channel window's FX tab with a plugin's parameters), Routing (Inputs; Mixes with a mix sent
//   to an output and one being added; an output showing a metered aux's LUFS), Phones (the
//   devices, a device being added with its QR code, the main mix asked first, a mix's levels,
//   an operator's, nothing set up yet; a browser for an in-ear mix added with its code, given a
//   pack, an aux bus unmarked as a pack), Recordings (Cantor Live: the list with waveforms, the
//   desk recording with the time running, a soundcheck playing with a section looped at 0.75×
//   and a channel kept live, its banner on the Console, the soundcheck's and "Load the desk"'s
//   confirmations, a server without the media library; a transcript asked for, being made, on
//   its row, read beside the sound) and
//   Config (each section; layers edited; the block size applied; an operator's), the Snapshot
//   menu open (an admin's and an
//   operator's; the delete confirmation), Routing for an
//   operator (read-only note), the desk not running, Cantor off (admin with Turn on, operator),
//   not allowed (a viewer; a site with users offers a sign-in), a server without Cantor and
//   reconnecting. Cantor Live 2: the auto-mix on and a ringing aux on the Console, the
//   channel window's Auto-mix, the bus editor's
//   feedback (a ring; notches), the starters for a new desk, chosen, and from the Snapshot menu.
//   Cantor Live 3: markers (on the list's waveforms, the Marker button and its popover while
//   recording, the soundcheck's markers panel);
//   Config ▸ Control surfaces (off; a Mackie surface and OSC on; who is on the OSC port). The
//   desk falling behind (the footer's warning while it is; the last time's figures after). The
//   desk's warnings (a recording that stopped by itself, on every page; one that didn't start;
//   the desk started again; changes not saved; the disk getting full; failed plugins; all at once: one bar, the others
//   listed).
//   Synthetic data only.
// - Both sizes run side by side, each with its own browser and stub (Oriel's scripts/shotsRun.mjs).
//   SHOTS_PICTURES=failed clicks through everything but keeps only the pictures of failed steps
//   (the full check runs this way); without it every picture is written.
// - A step that fails prints a "shots: " line (the checks count them) and the run goes on.

import { execSync } from "node:child_process";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { picturesOf, splitRun } from "../../oriel/scripts/shotsRun.mjs";
import { startStub } from "../../oriel/test/stub/server.mjs";
import { transcriptsStub } from "../../oriel/test/stub/routes/transcripts.mjs";
import { cantorControl, cantorRoutes, newRecordings, newVoice } from "../test/stub/cantor.mjs";
import { meterFrame } from "../test/stub/cantorDesk.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(process.argv[2] ?? process.env.CANTOR_SHOTS_DIR ?? join(tmpdir(), "cantor-shots"));
const CHROMIUM =
  process.env.CANTOR_CHROMIUM ??
  process.env.ORIEL_CHROMIUM ??
  join(homedir(), ".cache/ms-playwright/chromium_headless_shell-1223/chrome-headless-shell-linux64/chrome-headless-shell");
const SIZES = [
  [1920, 1080],
  [1366, 768],
];

const job = await splitRun({
  script: import.meta.url,
  out: OUT,
  jobs: SIZES.map(([w]) => String(w)),
  atOnce: SIZES.length,
  build: () => {
    if (process.env.CANTOR_SHOTS_NO_BUILD !== "1") execSync("npm run build", { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  },
});
const [w, h] = SIZES.find(([w]) => String(w) === job);
const { shot: shotOf, step, watch, finish } = picturesOf(OUT, w);

const control = cantorControl();
/** False: a server without Cantor (an older one). */
let withCantor = true;
const routes = cantorRoutes(control);
const stub = await startStub({
  dist: join(ROOT, "dist"),
  routes: [],
  addRoutes: [(ctx) => {
    const h = routes(ctx);
    return (req, res, info) => {
      if (withCantor || info.path !== "/server") return h(req, res, info);
      const server = ctx.fx.get("server");
      ctx.json(res, 200, { ...server, capabilities: server.capabilities.filter((c) => c !== "cantor") });
      return true;
    };
  }, transcriptsStub({ recordings: { a1: "Sunday 13 December", a2: "Band rehearsal" } })],
});
// A fake microphone, allowed without asking, so Talk can be held in the shots.
const browser = await chromium.launch({
  executablePath: CHROMIUM,
  args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"],
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** The routed meters sockets' timers (cleared at the end, so the script exits). */
const meterTimers = new Set();

async function settle(page, ms = 600) {
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.evaluate(() => document.fonts.ready);
  await sleep(ms);
}

const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
const page = await context.newPage();
watch(page);
// The meters socket: synthetic frames about 20 a second (the stub serves no sockets but its own).
await page.routeWebSocket(/\/api\/v1\/cantor\/meters/, (ws) => {
  let seq = 0;
  let rta = null;
  const t0 = Date.now();
  ws.onMessage((m) => {
    try {
      rta = JSON.parse(String(m)).rta ?? null;
    } catch {
      /* not ours */
    }
  });
  const timer = setInterval(() => {
    try {
      ws.send(meterFrame(control, seq++, (Date.now() - t0) / 1000, rta));
    } catch {
      clearInterval(timer);
    }
  }, 50);
  meterTimers.add(timer);
  ws.onClose(() => {
    clearInterval(timer);
    meterTimers.delete(timer);
  });
});
// The talkback socket: taken and its chunks dropped.
await page.routeWebSocket(/\/api\/v1\/cantor\/(talkback|headphones)/, (ws) => {
  ws.onMessage(() => {});
});
page.on("console", (m) => {
  if (m.type() === "error" && !/WebSocket|ERR_EMPTY_RESPONSE|ERR_CONNECTION|400|401|403|404|409|501/.test(m.text())) console.error(`[${w}] console: ${m.text()}`);
});
page.on("pageerror", (e) => console.error(`[${w}] page error: ${e.message}`));
const shot = (name) => shotOf(page, name);
/** Opens the app afresh with the routes' state as given. */
const open = async (state, hash = "", ms = 800) => {
  Object.assign(control, cantorControl(), state);
  await page.goto(`${stub.url}/${hash}`);
  await page.reload();
  await settle(page, ms);
};

// The connect screen: nothing answering, then a server that wants pairing.
stub.setMode("down");
await page.goto(stub.url + "/");
await settle(page);
await shot("connect");
stub.setMode("unpaired");
await page.goto(stub.url + "/");
await settle(page);
await shot("connect-pair");

stub.setMode("local");
// An admin with Cantor on: the pages.
for (const p of ["console", "phones", "recordings", "config"]) {
  await open({}, `#${p}`);
  await step(p, () => page.getByTestId(`page-${p}`).waitFor({ timeout: 3000 }));
  await shot(p);
}
// Routing: the Mixes tab (endpoints, listeners, delays, levels, the IEM flow), a mix sent to
// an output, a new output being added.
await open({}, "#config/routing", 1000);
await step("routing mixes", async () => {
  await page.getByRole("tab", { name: "Mixes → outputs" }).click();
  await page.getByTestId("routing-mixes").waitFor({ timeout: 3000 });
  await sleep(600);
});
await shot("routing-mixes");
await step("routing carry", async () => {
  await page.getByRole("button", { name: "Lobby feed to Lobby" }).click();
  await page.getByRole("button", { name: "Lobby feed to Lobby", pressed: true }).waitFor({ timeout: 3000 });
  await page.getByTestId("add-endpoint").click();
  await page.getByRole("textbox", { name: "New output's name" }).fill("Cry room");
  await sleep(400);
});
await shot("routing-mixes-edit");
// Config: each section (an admin), the layers being edited, and an operator's read-only view.
await open({}, "#config", 1000);
for (const sec of ["io", "desk", "monitoring", "snapshots", "engine"]) {
  await step(`config ${sec}`, async () => {
    await page.getByTestId(`config-${sec}`).click();
    await sleep(400);
  });
  await shot(`config-${sec}`);
}
await step("config layers", async () => {
  await page.getByTestId("config-desk").click();
  await page.getByTestId("add-layer").click();
  await page.getByTestId("layer-edit").getByRole("button", { name: /Pulpit/ }).click();
  await page.getByTestId("layer-edit").getByRole("button", { name: /Handheld/ }).click();
  await page.getByTestId("layer-edit").getByRole("button", { name: /Speech/ }).click();
  await page.getByTestId("layer-edit").scrollIntoViewIfNeeded();
  await sleep(300);
});
await shot("config-layers-edit");
await step("config layers saved", async () => {
  await page.getByTestId("save-layers").click();
  await page.getByTestId("save-layers").isDisabled();
  await sleep(400);
});
await step("config engine block", async () => {
  await page.getByTestId("config-engine").click();
  await page.getByTestId("block-size").selectOption("128");
  await page.getByTestId("apply-block").click();
  await page.getByText("Running now: 128.").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("config-engine-128");
await step("config engine: the limiter on, a wait too short", async () => {
  await page.getByTestId("limiter-on").click();
  await page.getByTestId("limiter-ceiling").fill("-3");
  await page.getByTestId("limiter-ceiling").press("Enter");
  await page.getByTestId("net-wait").getByRole("radio", { name: "Never later than" }).click();
  await page.getByTestId("net-wait-ms").fill("5");
  await page.getByTestId("net-wait-ms").press("Enter");
  await page.getByTestId("net-wait-short").getByText("BOOTH (Voice 1) needs 11 ms").waitFor({ timeout: 3000 });
  await page.getByTestId("plugins-load").getByText("Example Comp").waitFor({ timeout: 3000 });
  await page.getByTestId("sound-lost").getByText("41 ms of sound missing").waitFor({ timeout: 3000 });
  await page.getByTestId("sound-lost").scrollIntoViewIfNeeded();
  await sleep(300);
});
await shot("config-engine-limiter-wait");
// Turning Cantor off: who uses it, then what stops; cancelled, then done.
const desk = page.getByTestId("service-question");
const deskOff = async () => {
  await page.getByTestId("config-engine").click();
  await page.getByTestId("desk-off").click();
  await page.locator('[data-step="inUse"]').waitFor({ timeout: 3000 });
};
await open({}, "#config", 1000);
await step("config: turn Cantor off, who uses it", async () => {
  await deskOff();
  const focused = await page.evaluate(() => document.activeElement?.textContent?.trim());
  if (focused !== "Cancel") throw new Error(`the focus is on "${focused}", not Cancel`);
});
await shot("config-desk-off-1-in-use");
await step("config: turn Cantor off, what stops", async () => {
  await page.getByTestId("service-yes").click();
  await page.locator('[data-step="last"]').waitFor({ timeout: 3000 });
});
await shot("config-desk-off-2-last");
await step("config: turn Cantor off, cancelled, then done", async () => {
  await page.getByRole("button", { name: "Cancel" }).click();
  await desk.waitFor({ state: "detached", timeout: 3000 });
  if (await page.getByTestId("state-off").count()) throw new Error("cancelled, but Cantor is off");
  await deskOff();
  await page.getByTestId("service-yes").click();
  await page.locator('[data-step="last"]').waitFor({ timeout: 3000 });
  await page.getByTestId("service-yes").click();
  await page.getByTestId("state-off").waitFor({ timeout: 3000 });
});
await open({ role: "operator", access: "operatorPcs" }, "#config", 1000);
await step("config (operator)", () => page.getByTestId("config-readonly").waitFor({ timeout: 3000 }));
await shot("config-operator");

// Phones: a device added (its name, then its QR code and pairing code), one removed from the site
// (admins only), the main mix asked first, the Keys
// mix's levels, an operator (setup read-only), nothing set up yet.
await open({}, "#phones", 1000);
await step("phones: add a device", async () => {
  await page.getByTestId("add-device").click();
  await page.getByTestId("device-name").fill("Backing vocal");
  await sleep(200);
});
await shot("phones-add-name");
await step("phones: its code", async () => {
  await page.getByTestId("show-code").click();
  await page.getByTestId("pairing-code").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("phones-add");
await open({}, "#phones", 1000);
await step("phones: add a browser for an in-ear mix", async () => {
  await page.getByTestId("add-device").click();
  await page.getByRole("radio", { name: "A browser for an in-ear mix" }).click();
  await page.getByTestId("device-name").fill("Keys tablet");
  await sleep(200);
});
await shot("phones-add-browser-name");
await step("phones: the browser's code", async () => {
  await page.getByTestId("show-code").click();
  await page.getByTestId("pairing").getByText("/mix/").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("phones-add-browser");
await open({}, "#phones", 1000);
await step("phones: a browser given a pack", async () => {
  const row = page.getByTestId("device-Guitar tablet");
  await row.getByRole("checkbox").nth(1).check();
  await page.getByTestId("packs-card").getByRole("checkbox").nth(8).click();
  await row.getByRole("checkbox").nth(2).waitFor({ timeout: 3000 });
  await page.getByTestId("packs-card").scrollIntoViewIfNeeded();
  await sleep(200);
});
await shot("phones-packs");
await step("phones: a pack in use unmarked asks first", async () => {
  await page.getByTestId("packs-card").getByRole("checkbox", { name: "Bass pack" }).click();
  await page.getByTestId("unmark-warning").getByText("Bass tablet can't set").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("phones-unmark-pack");
await step("phones: unmarked", async () => {
  await page.getByTestId("unmark-confirm").click();
  await page.getByTestId("unmark-warning").waitFor({ state: "detached", timeout: 3000 });
  // (Once the desk has answered.)
  await page.getByTestId("packs-card").getByRole("checkbox", { name: "Bass pack", checked: false }).waitFor({ timeout: 3000 });
});
await open({}, "#phones", 1000);
await step("phones: remove one from the site", async () => {
  await page.getByRole("button", { name: "Remove Guest vocal from the site" }).click();
  await page.getByTestId("remove-confirm").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("phones-remove");
await step("phones: removed", async () => {
  await page.getByTestId("remove-confirm").click();
  await page.getByTestId("device-Guest vocal").waitFor({ state: "detached", timeout: 3000 });
});
await open({}, "#phones", 1000);
await step("phones: main mix asks first", async () => {
  await page.getByTestId("talkback-card").getByLabel("Main mix").check();
  await page.getByTestId("sends-warning").waitFor({ timeout: 3000 });
});
await shot("phones-confirm-main");
await open({}, "#phones", 1000);
await step("phones: the Keys mix", async () => {
  await page.getByTestId("mixes-card").getByRole("radio", { name: "Keys" }).click();
  await page.getByTestId("mixes-card").getByText("Listening now: Keys").waitFor({ timeout: 3000 });
  await page.getByTestId("mixes-card").scrollIntoViewIfNeeded();
});
await shot("phones-mix-keys");
await open({ role: "operator", access: "operatorPcs" }, "#phones", 1000);
await step("phones (operator)", async () => {
  await page.getByTestId("device-Drums").waitFor({ timeout: 3000 });
  if (await page.getByRole("button", { name: /^Remove / }).count()) throw new Error("an operator is offered to remove a phone");
});
await shot("phones-operator");
{
  const v = newVoice();
  Object.assign(v, { setUp: false, deskChannel: undefined, source: undefined, devices: [] });
  await open({ voice: v }, "#phones", 1000);
}
await step("phones: not set up", () => page.getByTestId("voice-setup").waitFor({ timeout: 3000 }));
await shot("phones-setup");

// Recordings (Cantor Live): recording now (the time running), a soundcheck with a section
// looped and a channel kept live (its banner on every page), the confirmations, no library.
const recNow = {
  folder: "Christmas rehearsal", seconds: 1325.4, bytes: 2_036_000_000, tracks: 8, channels: [1, 2, 5, 7, 8, 13, 14, 15], dropped_blocks: 0, error: null,
  markers: [
    { id: 1, at: 61.0, name: "Section: Worship", kind: "section", by: "Vesper" },
    { id: 2, at: 61.5, name: "Song: Morning Hymn", kind: "song", by: "Vesper" },
    { id: 3, at: 402.2, name: "Song: Rise Up", kind: "song", by: "Vesper" },
    { id: 4, at: 1290.8, name: "Keys too loud in the bridge", color: "#f5a524", by: "Operator" },
  ],
};
await open({ record: recNow }, "#recordings", 1200);
await step("recordings: recording", () => page.getByTestId("recording-now").waitFor({ timeout: 3000 }));
await shot("recordings-recording");
await step("recordings: marker popover", async () => {
  await page.getByTestId("marker-button").dispatchEvent("pointerdown");
  await page.getByTestId("marker-popover").waitFor({ timeout: 3000 });
});
await shot("recordings-marker-popover");
const live = Array.from({ length: 32 }, (_, i) => i === 12);
const sc = (more = {}) => ({
  name: "2026-12-13 09.58", playing: true, position: 1834.2, seconds: 4512.4, loop: false, section: { from: 1820, to: 1868.5, speed: 0.75 },
  inputs: [1, 2, 5, 7, 8, 13, 14, 15], live, tracks: [], ended: false, error: null, underruns: 0, ...more,
});
await open({ soundcheck: sc() }, "#recordings", 1200);
await step("recordings: soundcheck", () => page.getByTestId("soundcheck-card").waitFor({ timeout: 3000 }));
await shot("recordings-soundcheck");
await open({ soundcheck: sc({ playing: false, section: null }) }, "#console", 1200);
await step("soundcheck banner", () => page.getByTestId("soundcheck-banner").waitFor({ timeout: 3000 }));
await shot("console-soundcheck-banner");
await open({}, "#recordings", 1200);
await step("recordings: soundcheck confirm", async () => {
  await page.getByTestId("recording-Band rehearsal").getByTestId("soundcheck-start").click();
  await page.getByTestId("soundcheck-confirm").waitFor({ timeout: 3000 });
});
await shot("recordings-soundcheck-confirm");
await step("recordings: soundcheck on", async () => {
  await page.getByTestId("soundcheck-confirm").click();
  await page.getByTestId("soundcheck-banner").waitFor({ timeout: 3000 });
  await page.getByTestId("loop-setup").click();
  await sleep(300);
});
await shot("recordings-soundcheck-loop-setup");
await open({}, "#recordings", 1200);
await step("recordings: load the desk", async () => {
  await page.getByTestId("recording-Band rehearsal").getByRole("button", { name: "Load the desk…" }).click();
  await page.getByTestId("load-save").click();
  await page.getByTestId("load-recall").waitFor({ timeout: 3000 });
});
await shot("recordings-load-desk-recall");
await open({ library: false, recordings: [newRecordings()[2]] }, "#recordings", 1200);
await step("recordings: no library", () => page.getByTestId("recordings-list").waitFor({ timeout: 3000 }));
await shot("recordings-folder");
// A recording's transcript: asked for, under way (also on its row), read.
const transcripts = (body) => fetch(`${stub.url}/api/v1/__stub/transcripts`, { method: "POST", body: JSON.stringify(body) });
await open({}, "#recordings", 1200);
await step("recordings: transcript", async () => {
  const row = page.getByTestId("recording-2026-12-13 09.58");
  const dialog = page.getByTestId("transcript");
  await transcripts({ progress: 0.43 });
  await row.getByTestId("transcript-open").click();
  await page.getByTestId("transcript-make").waitFor({ timeout: 3000 });
  await dialog.getByLabel("Listen to").selectOption({ label: "Pastor" });
  await sleep(200);
  await shot("recordings-transcript-ask");
  await page.getByTestId("transcript-make").click();
  await dialog.getByText("43 %").waitFor({ timeout: 3000 });
  await shot("recordings-transcript-making");
  await page.keyboard.press("Escape");
  await row.getByText("Transcript being made: 43 %").waitFor({ timeout: 3000 });
  await shot("recordings-transcript-row");
  await row.getByTestId("transcript-open").click();
  await transcripts({ progress: 1 });
  await dialog.getByText("They did not make a plan").click({ timeout: 4000 });
  await dialog.locator(".line.here").waitFor({ timeout: 3000 });
  await sleep(700);
  await shot("recordings-transcript-read");
  await dialog.getByRole("button", { name: "Pause" }).click({ timeout: 3000 });
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "detached", timeout: 2000 });
});

// Config ▸ Control surfaces (Cantor Live 3): off; on with a Mackie surface connected and OSC
// listening to two tablets; an operator's.
await open({}, "#config", 800);
await step("config: surfaces", async () => {
  await page.getByTestId("config-surfaces").click();
  await page.getByTestId("surfaces-warning").waitFor({ timeout: 3000 });
});
await shot("config-surfaces-off");
await open({ surfaces: { mackie: "X-Touch", osc: { port: 9000, allow: ["192.168.1.40", "192.168.1.41"] } } }, "#config", 800);
await step("config: surfaces on", async () => {
  await page.getByTestId("config-surfaces").click();
  await page.getByTestId("osc-state").waitFor({ timeout: 3000 });
});
await shot("config-surfaces-on");
// Who is on the OSC port: two tablets (one subscribed with the meters and held back), a
// controller refused.
const t = Date.now();
await open({
  surfaces: { mackie: "X-Touch", osc: { port: 9000, allow: ["192.168.1.40", "192.168.1.41"] } },
  oscClients: [
    { address: "192.168.1.41", port: 9001, firstHeard: t - 900_000, lastHeard: t - 400, agoS: 0.4, messages: 1834, last: "/subscribe", subscriber: true, meters: true, subscribedForS: 8.2, held: true },
    { address: "192.168.1.40", port: 53122, firstHeard: t - 300_000, lastHeard: t - 12_000, agoS: 12, messages: 46, last: "/ch/3/fader", subscriber: false, meters: false, held: false },
  ],
  oscRefused: [{ address: "192.168.1.77", lastHeard: t - 95_000, agoS: 95, messages: 4 }],
}, "#config", 800);
await step("config: surfaces, who is on OSC", async () => {
  await page.getByTestId("config-surfaces").click();
  await page.getByTestId("osc-refused-sender").waitFor({ timeout: 3000 });
  await page.getByTestId("osc-refused").scrollIntoViewIfNeeded({ timeout: 3000 });
});
await shot("config-surfaces-osc-people");

// The Console: sends on faders, a solo, a custom layer, the DCAs, the bus tabs, mute groups.
await open({}, "#console", 1200);
await step("sends on faders", async () => {
  await page.getByTestId("bus-aux-1").getByRole("button", { name: "Sends" }).click();
  await page.getByText("Channel faders are sends to Wedge DS").waitFor({ timeout: 3000 });
  await sleep(400);
});
await shot("console-sends");
await open({}, "#console", 1000);
await step("solo", async () => {
  await page.getByRole("button", { name: "Solo Lead Vox in your headphones" }).click();
  await page.getByTestId("solo-info").waitFor({ timeout: 3000 });
  await page.getByTestId("mute-group-2").click();
  await sleep(500);
});
await shot("console-solo-mutegroup");
await step("custom layer", async () => {
  await page.getByTestId("layer-custom1").click();
  await page.getByRole("radio", { name: "Effects" }).click();
  await sleep(500);
});
await shot("console-layer-fx");
await step("DCAs", async () => {
  await page.getByTestId("layer-dca").click();
  await page.getByRole("radio", { name: "Matrix" }).click();
  await page.getByTestId("strip-dca-3").getByRole("button").first().click();
  await sleep(500);
});
await shot("console-dca-matrix");
await step("talk", async () => {
  await page.getByTestId("layer-in17").click();
  await page.getByRole("radio", { name: "In-ears" }).click();
  const b = await page.getByTestId("talk").boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await sleep(400);
});
await shot("console-talk");
await page.mouse.up();
await step("phones", async () => {
  await page.getByTestId("phones-config").click();
  await page.getByRole("dialog", { name: "Phones on this computer" }).waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("console-phones");
// Turned on in a browser: web audio over the socket, the status under Config says so.
await step("phones on", async () => {
  await page.getByRole("dialog", { name: "Phones on this computer" }).getByRole("switch").click();
  await page.getByTestId("phones-mode").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("console-phones-on");
await step("phones off", async () => {
  await page.getByRole("dialog", { name: "Phones on this computer" }).getByRole("switch").click();
  await page.keyboard.press("Escape");
  await sleep(200);
});
// The desk falling behind real time: the footer's quiet warning while it is, then the last
// time's figures.
const nowMs = Date.now();
await open({ behind: { now: true, count: 3, lastMs: 8.4, worstMs: 21.5, totalMs: 940, thresholdMs: 5, sinceMs: nowMs - 4000 } }, "#console", 1000);
await step("desk running behind", () => page.getByTestId("status-behind").getByText("Desk running behind — 8.4 ms").waitFor({ timeout: 3000 }));
await shot("console-behind");
await open({ behind: { now: false, count: 3, lastMs: 12.3, worstMs: 21.5, totalMs: 1290, thresholdMs: 5, sinceMs: nowMs - 600_000, last: { times: 2, lastedMs: 1350, worstMs: 12.3, endedMs: nowMs - 598_000 } } }, "#console", 1000);
await step("desk behind, over", () => page.getByTestId("status-behind").getByText("up to 12 ms late", { exact: false }).waitFor({ timeout: 3000 }));
await shot("console-behind-over");
// The desk's warnings (under the header, on every page): a recording that stopped by itself (the
// disk full; put aside with Dismiss; gone once a recording runs), one that didn't start, the
// desk started again, changes not saved, a recording in trouble, the disk getting full while one runs, failed plugins, everything at once, and after Cantor was
// turned off.
const stopped = {
  id: 7, recording: "Christmas rehearsal", started: true, atMs: nowMs - 240_000, why: "No space left on device (os error 28)", freeBytes: 12_300_000, keptSeconds: 1325.4,
};
const failed = [{ kind: "pluginFailed", strip: "channel 7", plugin: "Warm Compressor", error: "clap:/plugins/warm.clap#warm: the file isn't there" }];
const notSaved = [{ kind: "notSaved", file: "desk.json", error: "No space left on device (os error 28)" }];
for (const p of ["console", "phones", "recordings", "config"]) {
  await open({ recordingStopped: stopped }, `#${p}`, 1000);
  await step(`recording stopped: ${p}`, () => page.getByTestId("alert-stopped").getByText("Recording STOPPED at").waitFor({ timeout: 3000 }));
  if (p === "console" || p === "recordings") await shot(`alert-recording-stopped-${p}`);
}
await step("recording stopped: dismissed", async () => {
  await page.getByTestId("alert-dismiss").click();
  await page.getByTestId("alert-stopped").waitFor({ state: "detached", timeout: 3000 });
});
await open({ recordingStopped: stopped }, "#console", 1000);
await step("recording stopped: a recording runs again", async () => {
  await page.getByTestId("record-button").click();
  await page.getByTestId("alert-stopped").waitFor({ state: "detached", timeout: 3000 });
});
await open({ recordingStopped: { ...stopped, started: false, recording: "", why: "No such file or directory (os error 2)", freeBytes: undefined, keptSeconds: undefined } }, "#console", 1000);
await step("recording didn't start", () => page.getByTestId("alert-stopped").getByText("Recording did NOT start").waitFor({ timeout: 3000 }));
await shot("alert-recording-not-started");
const restarted = { id: 8, atMs: nowMs - 60_000, recording: { before: "Christmas rehearsal", now: "Christmas rehearsal (2)" }, stopped: ["player"] };
await open({ restarted }, "#console", 1000);
await step("started again", () => page.getByTestId("alert-restarted").getByText("goes on as").waitFor({ timeout: 3000 }));
await shot("alert-restarted");
await step("started again: dismissed", async () => {
  await page.getByTestId("alert-dismiss").click();
  await page.getByTestId("alert-restarted").waitFor({ state: "detached", timeout: 3000 });
});
await open({ problems: notSaved }, "#console", 1000);
await step("settings not saved", () => page.getByTestId("alert-saved").waitFor({ timeout: 3000 }));
await shot("alert-not-saved");
await open({ problems: failed }, "#console", 1000);
await step("plugin failed", () => page.getByTestId("alert-plugins").getByText("Warm Compressor").waitFor({ timeout: 3000 }));
await shot("alert-plugin-failed");
await open({ record: recNow, problems: [{ kind: "recordingTrouble", recording: recNow.folder, error: "Input/output error (os error 5)" }] }, "#console", 1000);
await step("recording trouble", () => page.getByTestId("alert-trouble").waitFor({ timeout: 3000 }));
await shot("alert-recording-trouble");
await open({ record: recNow, problems: [{ kind: "recordingLate", recording: recNow.folder }] }, "#recordings", 1000);
await step("the disk can't keep up", () => page.getByTestId("alert-late").waitFor({ timeout: 3000 }));
await shot("alert-recording-late");
await open({ problems: [{ kind: "sound", problem: "source_clock_wrong", error: "the clock of STAGE (Stage box) is wrong by 40 ms: its sound is played by when it arrives" }] }, "#console", 1000);
await step("a source's clock is wrong", () => page.getByTestId("alert-sound").getByText("wrong by 40 ms").waitFor({ timeout: 3000 }));
await shot("alert-source-clock");
const diskLow = { kind: "diskLow", recording: recNow.folder, freeBytes: 2_800_000_000 };
for (const p of ["console", "phones", "recordings", "config"]) {
  await open({ record: recNow, problems: [diskLow] }, `#${p}`, 1000);
  await step(`disk getting full: ${p}`, () => page.getByTestId("alert-disk").getByText("2.8 GB left, about").waitFor({ timeout: 3000 }));
  if (p === "console" || p === "recordings") await shot(`alert-disk-low-${p}`);
}
await open({ recordingStopped: stopped, problems: [diskLow] }, "#console", 1000);
await step("disk getting full, the recording stopped", async () => {
  await page.getByTestId("alert-stopped").waitFor({ timeout: 3000 });
  if (await page.getByTestId("alert-disk").count()) throw new Error("both banners show");
});
await open({ recordingStopped: stopped, problems: [...notSaved, ...failed, { ...failed[0], strip: "aux 2" }, { ...failed[0], strip: "main" }, { ...failed[0], strip: "fx 4" }] }, "#console", 1000);
await step("every warning: one bar, Mute in reach", async () => {
  await page.getByTestId("alert-stopped").waitFor({ timeout: 3000 });
  await page.getByTestId("alert-more").getByText("2 more").waitFor({ timeout: 3000 });
  if (await page.getByTestId("alert-saved").count()) throw new Error("a second bar shows");
  // A real click: it fails when something covers the button or it is off the window.
  await page.getByTestId("strip-ch-1").getByRole("button", { name: /mute/i }).first().click({ trial: true, timeout: 3000 });
});
await shot("alert-all");
await step("every warning: the others listed", async () => {
  await page.getByTestId("alert-more").click();
  await page.getByTestId("alert-saved").waitFor({ timeout: 3000 });
  await page.getByTestId("alert-plugins").getByText("and 1 more").waitFor({ timeout: 3000 });
});
await shot("alert-all-open");
await step("every warning: dismissed, the next one takes the bar", async () => {
  await page.keyboard.press("Escape");
  await page.getByTestId("alert-dismiss").click();
  await page.getByTestId("alert-stopped").waitFor({ state: "detached", timeout: 3000 });
  await page.getByTestId("alert-saved").waitFor({ timeout: 3000 });
  await page.getByTestId("alert-more").getByText("1 more").waitFor({ timeout: 3000 });
});
await open({ problems: [...notSaved, { kind: "waitingForNode", nodeHere: true }] }, "#console", 1000);
await step("the desk waits for the IDN Node", () => page.getByTestId("alert-node").waitFor({ timeout: 3000 }));
await shot("alert-node");
await open({ enabled: false, recordingStopped: stopped }, "#console", 1000);
await step("recording stopped, Cantor off", () => page.getByTestId("alert-stopped").waitFor({ timeout: 3000 }));
await shot("alert-recording-stopped-off");
// Arrow keys nudge the selected fader.
await open({}, "#console", 1000);
await step("keys", async () => {
  await page.getByTestId("strip-ch-3").getByRole("button").first().click();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await page.waitForFunction(() => document.querySelector('[data-testid="strip-ch-3"] [role=slider][aria-label="Hi-hat level"]')?.getAttribute("aria-valuenow") !== null);
  await sleep(500);
});
await shot("console-keys");

// The rack: the selected channel's main controls (Lead Vox: compressor, sends, EQ, RTA).
await open({}, "#console", 1000);
await step("rack", async () => {
  await page.getByTestId("layer-in1").click();
  await page.getByTestId("strip-ch-13").getByRole("button").first().click();
  await page.getByTestId("rack").waitFor({ timeout: 3000 });
  await sleep(700);
});
await shot("console-rack");
// The channel window: Channel, Sends & Output, FX, the presets menu.
await step("channel window", async () => {
  await page.getByTestId("full-channel").click();
  await page.getByTestId("channel-window").waitFor({ timeout: 3000 });
  await sleep(700);
});
await shot("channel-window");
await step("channel window: drag a band", async () => {
  const pt = page.getByTestId("channel-window").getByRole("slider", { name: /^Band 4/ }).first();
  const b = await pt.boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + 60, b.y + b.height / 2 - 50, { steps: 6 });
  await page.mouse.up();
  await page.getByTestId("cw-gate-mode").selectOption("ducker");
  await sleep(700);
});
await shot("channel-window-edited");
await step("channel window: sends", async () => {
  await page.getByTestId("cw-tab-sends").click();
  await page.getByTestId("cw-sends").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("channel-window-sends");
await step("channel window: FX", async () => {
  await page.getByTestId("cw-tab-fx").click();
  await page.getByTestId("cw-fx").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("channel-window-fx");
await step("channel window: FX, a plugin's parameters", async () => {
  await page.getByTestId("cw-fx").getByRole("button", { name: "Parameters" }).first().click();
  await page.getByTestId("cw-fx").getByRole("slider", { name: /Threshold/ }).first().waitFor({ timeout: 3000 });
  await page.getByTestId("cw-fx-on-3").click();
  await sleep(500);
});
await shot("channel-window-fx-params");
// Noise suppression's low-delay kind: the room not known, listening, learned.
await step("channel window: low-delay noise suppression", async () => {
  await page.getByTestId("cw-denoise-on").click();
  await page.getByTestId("cw-denoise-low_delay").click();
  await page.getByTestId("cw-denoise-learn").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("channel-noise-room");
await step("channel window: listening to the room", async () => {
  await page.getByTestId("cw-denoise-learn").click();
  await page.getByTestId("cw-denoise-stop").waitFor({ timeout: 3000 });
  await sleep(2600);
});
await shot("channel-noise-listening");
await step("channel window: the room learned", async () => {
  await page.getByTestId("cw-denoise-stop").click();
  await page.getByTestId("cw-denoise-forget").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("channel-noise-learned");
await step("channel presets", async () => {
  await page.getByTestId("cw-tab-channel").click();
  await page.getByTestId("presets-button").click();
  await page.getByTestId("presets-menu").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("channel-presets");
await step("channel presets: save", async () => {
  await page.getByTestId("presets-menu").getByRole("button", { name: "Save" }).click();
  await page.getByText("Saved as “Lead Vox”").waitFor({ timeout: 3000 });
  await page.getByTestId("cw-safe").click();
  await sleep(500);
});
await shot("channel-window-saved-safe");
// Recall safes on the console: the mode, a channel and the main bus safe, the snapshot menu.
await open({}, "#console", 1000);
await step("safes", async () => {
  await page.getByTestId("safes-mode").click();
  await page.getByRole("button", { name: "Lead Vox: recall safe" }).click();
  await page.getByRole("button", { name: "Main: recall safe" }).click();
  await sleep(500);
});
await shot("console-safes");
await step("safes done", async () => {
  await page.getByTestId("safes-mode").click();
  await page.getByTestId("snapshot-menu").click();
  await page.getByTestId("snapshot-safes").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("snapshot-safes");
// An operator's channel window: routing, link and safes are an admin's.
await open({ role: "operator", access: "operatorPcs" }, "#console", 1000);
await step("channel window (operator)", async () => {
  await page.getByTestId("full-channel").click();
  await page.getByTestId("channel-window").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("channel-window-operator");

// The bus editor (from a bus strip's EQ): Main's EQ and dynamics, its graphic EQ with a band
// drawn, the matrix contents screen (from the Matrix tab) and a matrix's Contents tab.
await open({}, "#console", 1000);
await step("bus editor", async () => {
  await page.getByTestId("bus-edit-main-1").click();
  await page.getByTestId("bus-window").waitFor({ timeout: 3000 });
  await sleep(700);
});
await shot("bus-editor");
await step("bus editor: graphic EQ", async () => {
  await page.getByTestId("bw-tab-geq").click();
  await page.getByTestId("geq").waitFor({ timeout: 3000 });
  const lanes = page.getByRole("group", { name: "Main graphic EQ bands" });
  const b = await lanes.boundingBox();
  // Sweep a gentle lift over 1–2 kHz (bands 18–21 of 31).
  await page.mouse.move(b.x + (b.width * 17.5) / 31, b.y + b.height * 0.4);
  await page.mouse.down();
  await page.mouse.move(b.x + (b.width * 20.5) / 31, b.y + b.height * 0.4, { steps: 6 });
  await page.mouse.up();
  await sleep(700);
});
await shot("bus-geq");
await step("matrix contents", async () => {
  await page.getByTestId("bus-window").getByRole("button", { name: "Close" }).click();
  await page.getByRole("radio", { name: "Matrix" }).click();
  await page.getByTestId("matrix-contents").click();
  await page.getByTestId("matrix-window").waitFor({ timeout: 3000 });
  await page.getByTestId("mx-1-1").getByRole("button").click();
  await sleep(600);
});
await shot("matrix-contents");
await step("matrix: one mix's contents", async () => {
  await page.getByTestId("matrix-window").getByRole("button", { name: /Cry room/ }).first().click();
  await page.getByTestId("matrix-single").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("bus-matrix-contents");

// The FX rack (an FX return strip's editor, its Effect page): FX 1's reverb, FX 2's delay with
// tap tempo, FX 5 (off) given a plugin (its dry/wet hint, its late blocks) and kept out of main.
await open({}, "#console", 1000);
await step("fx rack: reverb", async () => {
  await page.getByRole("radio", { name: "Effects" }).click();
  await page.getByTestId("bus-edit-fx-1").click();
  await page.getByTestId("fx-rack-1").waitFor({ timeout: 3000 });
  await sleep(600);
});
await shot("fx-rack-reverb");
await step("fx rack: sends to mixes", async () => {
  // The vocal reverb into the Hearing aux too (it already feeds both wedges and the choir fold).
  await page.getByTestId("fx-aux-on-6").click();
  await page.getByTestId("fx-aux-sends").scrollIntoViewIfNeeded();
  await sleep(600);
});
await shot("fx-rack-sends");
await step("fx rack: delay, tap tempo", async () => {
  await page.getByTestId("bus-window").getByRole("button", { name: "Next" }).click();
  await page.getByTestId("fx-rack-2").waitFor({ timeout: 3000 });
  for (let k = 0; k < 3; k++) {
    await page.getByTestId("fx-tap").click();
    await sleep(430);
  }
  await sleep(400);
});
await shot("fx-rack-delay");
await step("fx rack: a plugin on FX 5", async () => {
  for (let k = 0; k < 3; k++) await page.getByTestId("bus-window").getByRole("button", { name: "Next" }).click();
  await page.getByTestId("fx-rack-5").waitFor({ timeout: 3000 });
  await page.getByTestId("fx-mode-plugin").click();
  await page.getByTestId("plugins-fx:5").waitFor({ timeout: 3000 });
  await page.getByLabel("Plugin to add").selectOption({ label: "Example Echo · Example Audio (CLAP)" });
  await page.getByTestId("plugins-fx:5").getByRole("button", { name: "Add" }).click();
  await page.getByTestId("plugins-fx:5").getByRole("button", { name: "Parameters" }).first().click();
  await page.getByTestId("wet-hint").waitFor({ timeout: 3000 });
  // Its return kept out of main (only matrix mixes would hear it).
  await page.getByTestId("fx-to-main").click();
  await page.getByRole("button", { name: "Kept out of main" }).waitFor({ timeout: 3000 });
  await sleep(1200);
});
await shot("fx-rack-plugin");

// Loudness per bus: Wedge DS (aux 1) metered from its editor, then Routing's outputs showing
// its LUFS on the Wedges output (the desk kept as it is: no reload of the routes' state).
await open({}, "#console", 1000);
await step("bus editor: loudness on", async () => {
  await page.getByTestId("bus-edit-aux-1").click();
  await page.getByTestId("bus-window").waitFor({ timeout: 3000 });
  await page.getByTestId("bw-loudness").click();
  await page.getByTestId("bw-loudness-reset").waitFor({ timeout: 3000 });
  await sleep(900);
});
await shot("bus-loudness");
await step("routing: a metered aux", async () => {
  await page.getByTestId("bus-window").getByRole("button", { name: "Close" }).click();
  await page.getByRole("radiogroup", { name: "Pages" }).getByRole("radio", { name: "Config" }).click();
  await page.getByTestId("config-routing").click();
  await page.getByRole("tab", { name: "Mixes → outputs" }).click();
  await page.getByTestId("routing-mixes").waitFor({ timeout: 3000 });
  await page.getByTestId("lufs-Wedges-lufs:1:1").waitFor({ timeout: 3000 });
  await sleep(800);
});
await shot("routing-loudness");
// The headphone bus's editor (Previous from Main): its own Loudness switch, metered.
await open({}, "#console", 1000);
await step("bus editor: headphones loudness", async () => {
  await page.getByTestId("bus-edit-main-1").click();
  await page.getByTestId("bus-window").waitFor({ timeout: 3000 });
  await page.getByTestId("bus-window").getByRole("button", { name: "Previous" }).click();
  await page.getByTestId("bw-loudness").click();
  await page.getByTestId("bw-loudness-reset").waitFor({ timeout: 3000 });
  await sleep(900);
});
await shot("bus-loudness-headphones");

// Cantor Live 2: the auto-mix on with the speech channels in it (AUTO lit); aux 1 ringing ("Feedback 2.47 kHz"), aux 2 holding notches.
const ringing = [
  { bus: "aux 1", name: "Wedge DS", mode: "detect", rings: [2470], notches: [] },
  { bus: "aux 2", name: "Wedge SR", mode: "notch", rings: [], notches: [{ hz: 630, depthDb: 9 }, { hz: 3150, depthDb: 12 }] },
];
await open({ feedback: ringing }, "#console", 1000);
await step("auto-mix and feedback", async () => {
  await page.getByTestId("layer-in1").click();
  await page.getByTestId("bus-feedback-aux-1").waitFor({ timeout: 3000 });
  await page.getByTestId("strip-auto-16").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("console-automix-feedback");
await step("channel window: auto-mix", async () => {
  await page.getByTestId("strip-ch-16").getByRole("button").first().click();
  await page.getByTestId("full-channel").click();
  await page.getByTestId("cw-tab-sends").click();
  await page.getByTestId("cw-automix-card").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("channel-window-automix");
// The bus editor's feedback: aux 1 ringing (detect), aux 2 in notch mode with its notches.
await open({ feedback: ringing }, "#console", 1000);
await step("bus editor: feedback ring", async () => {
  await page.getByTestId("bus-edit-aux-1").click();
  await page.getByTestId("bw-feedback-ring").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("bus-feedback-ring");
await step("bus editor: notches", async () => {
  await page.getByTestId("bus-window").getByRole("button", { name: "Next" }).click();
  await page.getByTestId("bw-notches").waitFor({ timeout: 3000 });
  await sleep(400);
});
await shot("bus-feedback-notches");
// A new desk: the starters offered; one chosen shows the confirmation.
await open({ offerStarters: true, snapshots: [], activeSnapshot: undefined }, "#console", 1000);
await step("starters offered", () => page.getByTestId("starters-dialog").waitFor({ timeout: 3000 }));
await shot("starters-new-desk");
await step("starter chosen", async () => {
  await page.getByTestId("starters-dialog").getByRole("radio", { name: /Worship band/ }).click();
  await page.getByTestId("starters-confirm").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("starters-confirm");
// "Start from…" from the Snapshot menu (an operator may).
await open({ role: "operator", access: "operatorPcs" }, "#console");
await step("start from", async () => {
  await page.getByTestId("snapshot-menu").click();
  await page.getByTestId("start-from").click();
  await page.getByTestId("starters-dialog").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("starters-menu");

// The Snapshot menu open.
await open({}, "#console");
await step("snapshot menu", async () => {
  await page.getByTestId("snapshot-menu").click();
  await page.getByRole("listbox", { name: "Snapshots" }).waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("snapshot-menu");
await step("snapshot delete", async () => {
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await page.getByTestId("snapshot-delete-confirm").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("snapshot-delete");
// An operator: recall only.
await open({ role: "operator", access: "operatorPcs", changed: true }, "#console");
await step("snapshot menu (operator)", async () => {
  await page.getByTestId("snapshot-menu").click();
  await page.getByRole("listbox", { name: "Snapshots" }).waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("snapshot-menu-operator");
// No snapshot recalled yet, none stored.
await open({ snapshots: [], activeSnapshot: undefined }, "#console");
await step("snapshot menu (empty)", async () => {
  await page.getByTestId("snapshot-menu").click();
  await page.getByText("No snapshots yet.").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("snapshot-menu-empty");

// An operator on Routing: what admins change, read-only.
await open({ role: "operator", access: "operatorPcs" }, "#config/routing");
await step("routing (operator)", () => page.getByTestId("routing-readonly").waitFor({ timeout: 3000 }));
await shot("routing-operator");

// On, but the desk doesn't run.
await open({ running: false, problem: "No sound card answered: the desk can't start." }, "#console");
await step("desk problem", () => page.getByTestId("desk-problem").waitFor({ timeout: 3000 }));
await shot("desk-problem");

// Cantor off: an admin may turn it on, an operator is told who can.
await open({ enabled: false }, "#console");
await step("off (admin)", () => page.getByTestId("state-off").getByRole("button", { name: "Turn on" }).waitFor({ timeout: 3000 }));
await shot("off-admin");
await step("turn on", async () => {
  await page.getByTestId("state-off").getByRole("button", { name: "Turn on" }).click();
  await page.getByTestId("page-console").waitFor({ timeout: 3000 });
});
await open({ enabled: false, role: "operator", access: "operatorPcs" }, "#console");
await step("off (operator)", () => page.getByTestId("state-off").waitFor({ timeout: 3000 }));
await shot("off-operator");

// A viewer: not allowed (a site with user accounts offers a sign-in).
await open({ role: "viewer", access: "users" }, "#console");
await step("not allowed (users)", () => page.getByRole("button", { name: "Sign in" }).waitFor({ timeout: 3000 }));
await shot("not-allowed");
await open({ role: "viewer", access: "operatorPcs" }, "#console");
await step("not allowed (PC role)", () => page.getByTestId("state-notAllowed").waitFor({ timeout: 3000 }));
await shot("not-allowed-pc");

// A server without Cantor.
withCantor = false;
await open({}, "#console");
await step("unsupported", () => page.getByTestId("state-unsupported").waitFor({ timeout: 3000 }));
await shot("unsupported");
withCantor = true;

// The connection lost while on the Console.
await open({}, "#console");
stub.setMode("down");
await step("reconnecting", () => page.getByTestId("reconnecting").waitFor({ timeout: 5000 }));
await sleep(300);
await shot("reconnecting");
stub.setMode("local");

await context.close();

for (const t of meterTimers) clearInterval(t);
await browser.close();
await stub.close();
await finish();
