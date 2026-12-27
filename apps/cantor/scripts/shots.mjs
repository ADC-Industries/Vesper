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
//   to an output and one being added; an output showing a metered aux's LUFS) and
//   Config (each section; layers edited; the block size applied; an operator's), the Snapshot
//   menu open (an admin's and an
//   operator's; the delete confirmation), Routing for an
//   operator (read-only note), the desk not running, Cantor off (admin with Turn on, operator),
//   not allowed (a viewer; a site with users offers a sign-in), a server without Cantor and
//   reconnecting. Synthetic data only.
// - A step that fails prints a "shots: " line (the checks count them) and the run goes on.

import { execSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { startStub } from "../../oriel/test/stub/server.mjs";
import { cantorControl, cantorRoutes } from "../test/stub/cantor.mjs";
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

if (process.env.CANTOR_SHOTS_NO_BUILD !== "1") execSync("npm run build", { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
mkdirSync(OUT, { recursive: true });

const control = cantorControl();
/** A server without Cantor (an older one): the stub's own `/server`. */
let withCantor = true;
const routes = cantorRoutes(control);
const stub = await startStub({
  dist: join(ROOT, "dist"),
  routes: [],
  addRoutes: [(ctx) => {
    const h = routes(ctx);
    return (req, res, info) => (!withCantor && info.path === "/server" ? false : h(req, res, info));
  }],
});
// A fake microphone, allowed without asking, so Talk can be held in the shots.
const browser = await chromium.launch({
  executablePath: CHROMIUM,
  args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"],
});
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let written = 0;
/** The routed meters sockets' timers (cleared at the end, so the script exits). */
const meterTimers = new Set();

async function settle(page, ms = 600) {
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.evaluate(() => document.fonts.ready);
  await sleep(ms);
}

async function step(label, fn) {
  try {
    await fn();
  } catch (e) {
    console.warn(`shots: ${label}: ${e.message.split("\n")[0]}`);
  }
}

for (const [w, h] of SIZES) {
  const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
  const page = await context.newPage();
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
  const shot = async (name) => {
    await page.screenshot({ path: join(OUT, `${w}-${name}.png`) });
    written++;
  };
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
  // An admin with Cantor on: the three pages.
  for (const p of ["console", "routing", "config"]) {
    await open({}, `#${p}`);
    await step(p, () => page.getByTestId(`page-${p}`).waitFor({ timeout: 3000 }));
    await shot(p);
  }
  // Routing: the Mixes tab (endpoints, listeners, delays, levels, the IEM flow), a mix sent to
  // an output, a new output being added.
  await open({}, "#routing", 1000);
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
  await open({ role: "operator", access: "operatorPcs" }, "#config", 1000);
  await step("config (operator)", () => page.getByTestId("config-readonly").waitFor({ timeout: 3000 }));
  await shot("config-operator");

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
    await page.getByRole("radiogroup", { name: "Pages" }).getByRole("radio", { name: "Routing" }).click();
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
  await open({ role: "operator", access: "operatorPcs" }, "#routing");
  await step("routing (operator)", () => page.getByText("A site admin changes these").waitFor({ timeout: 3000 }));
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
}

for (const t of meterTimers) clearInterval(t);
await browser.close();
await stub.close();
console.log(`${written} shots in ${OUT}`);
