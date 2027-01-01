// Screenshots of Transept's screens against Oriel's stub server (apps/oriel/test/stub/, with
// Transept's routes from test/stub/transept.mjs), for design reviews.
//
//   npm run shots [-- <output folder>]
//
// Linux only for now: it drives the headless Chromium shell that Playwright installed on the
// build machine. Set TRANSEPT_CHROMIUM (or ORIEL_CHROMIUM) to another Chromium / Chrome binary.
//
// - Builds `dist/` first unless TRANSEPT_SHOTS_NO_BUILD=1.
// - Output folder: the first argument, else TRANSEPT_SHOTS_DIR, else <tmp>/transept-shots. The
//   PNGs are never committed.
// - At 1920×1080 and 1366×768: connect (no server answering), pairing, the Switcher page
//   (admin; live H.264 video decoded by WebCodecs), a transition under way with fade to black
//   on, the fade-to-black hold, an unreachable camera, a preset's store/rename dialog, a stream
//   with the engine's error, the Rundown tab (mid-show with the on-air item's time, Page Down to
//   the next item, held and over time, no rundown active), Library ▸ Rundowns (the editor, a field
//   error, an operator's read-only view), the JPEG fallback (no VideoDecoder) with its note, Library
//   ▸ Inputs (a title with its live text, adding a title and a Vesper screen, an input in use
//   refused), Library ▸ Scenes (the editor with a layer picked, a drag and a field error from the
//   server, a camera's own scene, the global layers, a scene from the collection with an input
//   missing, an operator's view: scenes editable, Add title in Inputs), the Switcher's Layers
//   panel with show/hide and a luma wipe, Config ▸ Cameras (the list, adding a PTZOptics camera over VISCA TCP, a field
//   error from the server, opened from the Switcher's camera settings button, an operator's
//   read-only view), captions (Program's CC overlay, a line typed; Config ▸ Captions: not set up,
//   saved, an operator), Config ▸ Output (admin, the restart
//   confirmation, the format set differing from the running one, the server's 409 lock message,
//   an operator, the vertical version turned on, its separate mode, a vertical program), the Switcher with
//   the vertical version (following program; separate: its pair, a vertical cut), Library ▸ Scenes'
//   vertical framing (a layer placed; the note while following), the top bar's format dialog (admin, its restart question, an operator), the
//   stream mix strip (meters, a fader moved, a solo cleared, mixed in Cantor, the headphones on, widened with its divider), Config ▸ Stream
//   sound (admin, mixed in Cantor, an operator), the
//   Stream & record panel (idle, the Go live hold, live with a destination reconnecting and an
//   alert, the End the stream confirmation, recording with ISO, paused, under ten minutes of disk
//   left), tally (scene tiles, camera chips, Library ▸ Inputs: red on program, green on preview), Config ▸ Streaming (the
//   destinations with a key set, editing one with its key kept, adding YouTube, while live, an
//   operator), Config ▸ Recording (admin, operator), the format locked while live (Config ▸
//   Output and the dialog), Transept off (admin with Turn on, operator), not allowed (a viewer; a
//   site with users offers a sign-in) and reconnecting; the top bar's ON AIR / REC chips (and the
//   window's title), the Switcher's scene thumbnails (live; with the multiview showing Preview and
//   Program only, the engine's drawings, there and in Library ▸ Scenes), Config ▸ Output's
//   Multiview card (a layout picked), and the unsaved-changes question (a
//   rundown, a scene, a Config section), Config ▸ Controllers (the browser's note; with a
//   stand-in desktop shell: a Stream Deck's keys with tally, a cut and a held fade to black from
//   the deck, a key's action, a MIDI pad learned). Synthetic data only.
// - The video socket is mocked here (Playwright's `routeWebSocket`): pictures drawn in the
//   browser at shot time, JPEG from a canvas and H.264 from Chromium's own WebCodecs encoder
//   (OpenH264). Nothing generated is written to disk.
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
import { liveStream, multiviewOf, recordingNow, transeptControl, transeptRoutes } from "../test/stub/transept.mjs";
import { cantorMix } from "../test/stub/sound.mjs";
import { rundownRoutes, sampleRundowns } from "../test/stub/rundowns.mjs";
import { captionRoutes, liveCaptions } from "../test/stub/captions.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(process.argv[2] ?? process.env.TRANSEPT_SHOTS_DIR ?? join(tmpdir(), "transept-shots"));
const CHROMIUM =
  process.env.TRANSEPT_CHROMIUM ??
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
    if (process.env.TRANSEPT_SHOTS_NO_BUILD !== "1") execSync("npm run build", { cwd: ROOT, stdio: ["ignore", "ignore", "inherit"] });
  },
});
const [w, h] = SIZES.find(([w]) => String(w) === job);
const { shot: shotOf, step, watch, finish } = picturesOf(OUT, w);

const control = transeptControl();
const stub = await startStub({ dist: join(ROOT, "dist"), routes: [], addRoutes: [rundownRoutes(control), captionRoutes(control), transeptRoutes(control)] });
const browser = await chromium.launch({ executablePath: CHROMIUM });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------------------------------------------------------------- video pictures

/** The stub's multiview layout, each tile with a colour and its label. */
function multiviewTiles() {
  const c = transeptControl();
  const bg = { "cam-1": "#2A2D33", "cam-2": "#2E3A30", "cam-3": "#3A3148", "scene-sermon": "#2E3A30", "scene-pip": "#24425C", "scene-brb": "#22252B", "in-lobby": "#3A3A2A", "in-logo": "#2B3F66", "in-black": "#16285A" };
  const name = (t) => (t.kind === "camera" ? c.cameras.find((x) => x.id === t.id)?.name : t.kind === "scene" ? c.scenes.find((x) => x.id === t.id)?.name : t.kind === "input" ? c.inputs.find((x) => x.id === t.id)?.name : t.kind.toUpperCase());
  return multiviewOf(c).map((t) => ({ rect: t.rect, bg: bg[t.id] ?? (t.kind === "program" ? "#2E3A30" : "#2A2D33"), label: name(t) ?? "" }));
}

/** One synthetic picture per camera (and black), as JPEG and as an H.264 IDR, drawn in the browser. */
async function makePictures() {
  const page = await browser.newPage();
  await page.goto(stub.url + "/");
  const out = await page.evaluate(async (cams) => {
    const W = 1280;
    const H = 720;
    const codec = "avc1.42E01F";
    const draw = (g, cam) => {
      g.fillStyle = cam ? cam.bg : "#000";
      g.fillRect(0, 0, W, H);
      if (!cam) return;
      if (cam.tiles) {
        for (const t of cam.tiles) {
          const [x, y, w, h] = [t.rect[0] * W, t.rect[1] * H, t.rect[2] * W, t.rect[3] * H];
          g.fillStyle = t.bg;
          g.fillRect(x + 2, y + 2, w - 4, h - 4);
          g.fillStyle = "rgba(255,255,255,0.18)";
          g.beginPath();
          g.ellipse(x + w / 2, y + h * 0.82, w * 0.12, h * 0.3, 0, Math.PI, 0);
          g.fill();
          g.fillStyle = "rgba(0,0,0,0.6)";
          g.fillRect(x + 2, y + h - 22, w - 4, 20);
          g.fillStyle = "#fff";
          g.font = "600 13px sans-serif";
          g.fillText(t.label, x + 8, y + h - 7);
        }
        return;
      }
      g.fillStyle = "rgba(0,0,0,0.25)";
      g.fillRect(0, H * 0.78, W, H * 0.22);
      g.fillStyle = "rgba(255,255,255,0.16)";
      for (const [l, w, h] of cam.figs) {
        const x = (l / 100) * W;
        const fw = (w / 100) * W;
        const fh = (h / 100) * H;
        g.beginPath();
        g.ellipse(x + fw / 2, H * 0.78, fw / 2, fh, 0, Math.PI, 0);
        g.fill();
      }
      g.fillStyle = "rgba(255,255,255,0.85)";
      g.font = "600 34px sans-serif";
      g.fillText(cam.label, 40, 64);
    };
    const toB64 = (u8) => {
      let s = "";
      for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode(...u8.subarray(i, i + 0x8000));
      return btoa(s);
    };
    const canEncode = typeof VideoEncoder !== "undefined" && (await VideoEncoder.isConfigSupported({ codec, width: W, height: H, avc: { format: "annexb" } })).supported;
    const result = {};
    for (const [key, cam] of Object.entries({ ...cams, black: null })) {
      const cv = new OffscreenCanvas(W, H);
      draw(cv.getContext("2d"), cam);
      const blob = await cv.convertToBlob({ type: "image/jpeg", quality: 0.8 });
      const jpeg = toB64(new Uint8Array(await blob.arrayBuffer()));
      let h264 = null;
      if (canEncode) {
        const chunks = [];
        const enc = new VideoEncoder({
          output: (c) => {
            const b = new Uint8Array(c.byteLength);
            c.copyTo(b);
            chunks.push(b);
          },
          error: () => {},
        });
        enc.configure({ codec, width: W, height: H, avc: { format: "annexb" }, latencyMode: "realtime" });
        const f = new VideoFrame(cv, { timestamp: 0 });
        enc.encode(f, { keyFrame: true });
        f.close();
        await enc.flush();
        enc.close();
        if (chunks[0]) h264 = toB64(chunks[0]);
      }
      result[key] = { jpeg, h264 };
    }
    return { pictures: result, codec, width: W, height: H };
  }, {
    "cam-1": { label: "Wide", bg: "#2A2D33", figs: [[30, 5, 22], [47, 6, 26], [64, 5, 21]] },
    "cam-2": { label: "Pulpit", bg: "#2E3A30", figs: [[42, 16, 52]] },
    "cam-3": { label: "Band", bg: "#3A3148", figs: [[20, 11, 46], [44, 12, 52], [69, 11, 44]] },
    multiview: { label: "", bg: "#0b0c0f", figs: [], tiles: multiviewTiles() },
  });
  await page.close();
  const pics = {};
  for (const [k, v] of Object.entries(out.pictures)) pics[k] = { jpeg: Buffer.from(v.jpeg, "base64"), h264: v.h264 ? Buffer.from(v.h264, "base64") : null };
  return { ...out, pictures: pics };
}

const video = await makePictures();
if (!video.pictures["cam-1"].h264) console.warn("shots: this Chromium has no H.264 encoder: the H.264 shot shows JPEG");

/** A picture message: the 24-byte header and the picture. */
function pictureMessage(stream, generation, seq, data) {
  const h = Buffer.alloc(24);
  h.writeUInt8(1, 0);
  h.writeUInt8(["program", "preview", "inputs", "vertProgram", "vertPreview"].indexOf(stream), 1);
  h.writeUInt8(1, 2);
  h.writeUInt32LE(generation, 4);
  h.writeBigUInt64LE(BigInt(seq), 8);
  h.writeBigUInt64LE(BigInt(seq) * 33333n, 16);
  return Buffer.concat([h, data]);
}

/** The video socket, mocked: each stream subscribed gets its `stream` message and a picture of its bus's camera five times a second. */
async function mockVideo(page) {
  await page.routeWebSocket(/\/api\/v1\/transept\/video/, (ws) => {
    const subs = new Map();
    let seq = 0;
    const timer = setInterval(() => {
      for (const [stream, format] of subs) {
        if (control.videoError) continue;
        const sw = control.switcher;
        const v = control.vertical;
        const scene = stream === "program" ? sw.program : stream === "vertProgram" ? ((v.mode ?? "follow") === "follow" ? sw.program : v.program) : stream === "vertPreview" ? v.preview : sw.preview;
        // A scene made here shows its first camera's picture.
        const made = control.scenes.find((x) => x.id === scene)?.layers.find((l) => l.source.kind === "camera")?.source.camera;
        const cam = made ?? control.cameras[Number(String(scene).replace("scene-", "")) - 1]?.id;
        const pic = video.pictures[stream === "inputs" ? "multiview" : stream === "program" && sw.ftb ? "black" : (cam ?? "black")];
        const data = format === "jpeg" || !pic.h264 ? pic.jpeg : pic.h264;
        ws.send(pictureMessage(stream, 1, ++seq, data));
      }
    }, 200);
    // (unref: a context closed without a close event mustn't keep the script running)
    timer.unref();
    ws.onMessage((m) => {
      const req = JSON.parse(String(m));
      if (req.type !== "subscribe") return;
      for (const s of req.streams) {
        const format = req.format === "jpeg" || !video.pictures["cam-1"].h264 ? "jpeg" : "h264";
        subs.set(s, format);
        if (control.videoError) ws.send(JSON.stringify({ type: "streamError", stream: s, message: control.videoError }));
        else ws.send(JSON.stringify({ type: "stream", stream: s, generation: 1, codec: format === "jpeg" ? "jpeg" : video.codec, width: video.width, height: video.height, fps: format === "jpeg" ? 15 : 30 }));
      }
    });
    ws.onClose(() => clearInterval(timer));
  });
}

/** The headphones monitor socket: a soft 440 Hz sine as solo chunks, one per 1/30 s. */
async function mockMonitor(page) {
  await page.routeWebSocket(/\/api\/v1\/transept\/sound\/monitor/, (ws) => {
    let seq = 0;
    const frames = 1600;
    const timer = setInterval(() => {
      const b = Buffer.alloc(16 + frames * 4);
      b.writeUInt8(1, 0);
      b.writeUInt8(1, 1);
      b.writeUInt8(2, 2);
      b.writeUInt32LE(48000, 4);
      b.writeBigUInt64LE(BigInt(seq), 8);
      for (let i = 0; i < frames; i++) {
        const v = Math.round(Math.sin((2 * Math.PI * 440 * (seq + i)) / 48000) * 3000);
        b.writeInt16LE(v, 16 + i * 4);
        b.writeInt16LE(v, 18 + i * 4);
      }
      seq += frames;
      ws.send(b);
    }, 33);
    timer.unref();
    ws.onClose(() => clearInterval(timer));
  });
}

/** Waits until both monitors draw pictures. */
async function videoLive(page) {
  await page.locator('[data-testid="monitor-program"] canvas:not(.hidden)').waitFor({ timeout: 5000 });
  await page.locator('[data-testid="monitor-preview"] canvas:not(.hidden)').waitFor({ timeout: 5000 });
  await sleep(400);
}

async function settle(page, ms = 600) {
  await page.waitForLoadState("networkidle").catch(() => {});
  await page.evaluate(() => document.fonts.ready);
  await sleep(ms);
}

const context = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
const page = await context.newPage();
watch(page);
page.on("console", (m) => {
  if (m.type() === "error" && !/WebSocket|ERR_EMPTY_RESPONSE|ERR_CONNECTION|400|401|403|404|409|501/.test(m.text())) console.error(`[${w}] console: ${m.text()}`);
});
page.on("pageerror", (e) => console.error(`[${w}] page error: ${e.message}`));
// Reloading over unsaved changes: the browser's own question, answered Leave.
page.on("dialog", (d) => void d.accept());
await mockVideo(page);
await mockMonitor(page);
const shot = (name) => shotOf(page, name);
/** Opens the app afresh with the routes' state as given. */
const open = async (state, hash = "", ms = 1000) => {
  Object.assign(control, transeptControl(), state);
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
// Signed in as an admin with Transept on: the Switcher page with live H.264 video.
await open({}, "#switcher");
await step("switcher", async () => {
  await page.getByTestId("switcher").waitFor({ timeout: 3000 });
  await videoLive(page);
});
await shot("switcher");
// The fade-to-black hold, part way (a click alone never fades).
await step("ftb hold", async () => {
  const box = await page.getByTestId("ftb").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await sleep(260);
  await shot("ftb-hold");
  await page.mouse.up();
});
// A preset's store / rename dialog (Shift+click).
await step("preset dialog", async () => {
  await page.getByRole("radio", { name: "Pulpit" }).click();
  await page.getByRole("button", { name: "Recall Close" }).click({ modifiers: ["Shift"] });
  await page.getByRole("dialog").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("preset-dialog");
  await page.getByRole("button", { name: "Cancel" }).click();
});
// An unreachable camera picked.
await step("unreachable camera", async () => {
  await page.getByRole("radio", { name: "Band" }).click();
  await page.getByTestId("camera-status").getByText("Unreachable").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("camera-unreachable");

// A transition under way on the T-bar, fade to black on, a wipe chosen.
await open(
  { switcher: { ...transeptControl().switcher, inTransition: true, position: 0.42, ftb: true, ftbLevel: 1, transition: { kind: "wipeRight", durationMs: 2000 } } },
  "#switcher",
);
await step("transition", () => videoLive(page));
await shot("transition-ftb");

// The engine's error on the streams.
await open({ videoError: "No picture source: Transept isn't running on this server" }, "#switcher");
await step("stream error", () => page.getByText("No picture source").first().waitFor({ timeout: 3000 }));
await shot("stream-error");

// Captions: closed captions going out (the Program panel's CC overlay), then a line typed.
await open({ captions: liveCaptions("closed") }, "#switcher");
await step("captions", async () => {
  await page.getByTestId("program-cc").waitFor({ timeout: 3000 });
  await videoLive(page);
});
await shot("switcher-captions");
await step("captions typed", async () => {
  await page.getByTestId("captions-text").fill("Please stand for the blessing");
  await page.getByTestId("captions-text").press("Enter");
  await page.getByTestId("captions-line").getByText("Please stand for the blessing").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("switcher-captions-typed");

// The Switcher's scene list with live thumbnails (the multiview's tiles, label strips cut off).
await open({}, "#switcher");
await step("switcher scenes", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scenes").locator("canvas:not(.hidden)").first().waitFor({ timeout: 5000 });
  await videoLive(page);
});
await shot("switcher-scenes");
// The multiview with Preview and Program only: the scenes show the engine's drawing of each
// (GET …/scenes/{id}/thumbnail), asked for every few seconds; the same in Library ▸ Scenes.
await open({ multiviewLayout: "buses" }, "#switcher");
await step("switcher scene stills", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scenes").locator(".still img").first().waitFor({ timeout: 5000 });
  await videoLive(page);
});
await shot("switcher-scene-stills");
await open({ multiviewLayout: "buses" }, "#library");
await step("library scene stills", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scene-list").locator(".still img").first().waitFor({ timeout: 5000 });
  await sleep(200);
});
await shot("library-scene-stills");

// Tally: "Slides + speaker" on program puts Cam 2 and the lyrics screen on air (red), its
// hidden band inset not; Cam 1 on preview (green). Scene tiles, camera chips, Library inputs.
const tallied = { switcher: { ...transeptControl().switcher, program: "scene-pip", preview: "scene-1" } };
await open(tallied, "#switcher");
await step("switcher tally", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scenes").locator('[data-tally="program"]').first().waitFor({ timeout: 3000 });
  await page.getByTestId("cameras").locator('[data-tally="program"]').first().waitFor({ timeout: 3000 });
  if ((await page.getByTestId("scenes").locator('[data-tally="program"]').count()) !== 2) throw new Error("expected the pip scene and Cam 2's scene on program");
  if ((await page.getByTestId("cameras").locator('[data-tally="preview"]').count()) !== 1) throw new Error("expected Cam 1 on preview");
  await videoLive(page);
});
await shot("switcher-tally");
await open(tallied, "#library");
await step("library inputs tally", async () => {
  await page.getByTestId("page-library").waitFor({ timeout: 3000 });
  await page.getByRole("tab", { name: /Inputs/ }).click();
  await page.getByTestId("input-list").locator('[data-tally="program"]').nth(1).waitFor({ timeout: 3000 });
  await sleep(400);
});
await shot("library-inputs-tally");

// The Rundown tab mid-show: Worship on air (its time left), Scripture next on preview, done items ticked.
const min = 60_000;
const midShow = {
  rundowns: sampleRundowns(),
  rundown: { rundown: "run-1", cued: "i-4", onAir: "i-3", onAirSince: Date.now() - 14 * min - 20_000, next: "i-5" },
  switcher: { ...transeptControl().switcher, program: "scene-3", preview: "scene-2" },
};
await open(midShow, "#switcher");
await step("rundown live", async () => {
  await page.getByTestId("rundown-timing").waitFor({ timeout: 3000 });
  await videoLive(page);
});
await shot("rundown-live");
// Page Down: the next item (Sermon) to preview.
await step("rundown page down", async () => {
  await page.keyboard.press("PageDown");
  await page.locator('[data-item="i-5"].next').waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("rundown-next");
// Held: the Sermon ran over and a scene picked by hand is on program.
await open(
  {
    ...midShow,
    rundown: { rundown: "run-1", cued: "i-5", onAir: "i-5", onAirSince: Date.now() - 38 * min, held: true, next: "i-6" },
    switcher: { ...transeptControl().switcher, program: "scene-1", preview: "scene-2" },
  },
  "#switcher",
);
await step("rundown held", () => page.locator('[data-testid="rundown-timing"].held').waitFor({ timeout: 3000 }));
await shot("rundown-held");
// No rundown active: the picker.
await open({ rundowns: sampleRundowns() }, "#switcher");
await step("rundown pick", async () => {
  await page.getByRole("tab", { name: /Rundown/ }).click();
  await page.getByTestId("rundown-pick").waitFor({ timeout: 3000 });
});
await shot("rundown-pick");

// Library ▸ Rundowns: the editor, then a field error on Save.
await open({ rundowns: sampleRundowns(), rundown: { rundown: "run-1", next: "i-1" } }, "#library");
await step("rundown editor", async () => {
  const tab = page.getByRole("tab", { name: /Rundowns/ });
  if (await tab.count()) await tab.click();
  await page.getByTestId("rundown-editor").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("rundown-editor");
await step("rundown editor error", async () => {
  await page.getByTestId("rundown-add").selectOption({ label: "Band" });
  const titles = page.getByTestId("rundown-edit-items").getByRole("textbox", { name: /^Title of item/ });
  await titles.nth(2).fill("");
  await page.getByTestId("rundown-save").click();
  await page.getByTestId("rundown-editor").getByRole("alert").first().waitFor({ timeout: 3000 });
  await page.getByTestId("rundown-edit-items").locator("li").last().scrollIntoViewIfNeeded();
  await sleep(200);
});
await shot("rundown-editor-error");
// Another rundown picked over unsaved changes: asked first; Cancel stays, Discard goes.
await step("rundown unsaved", async () => {
  await page.getByTestId("rundown-row").nth(1).click();
  await page.getByTestId("unsaved-prompt").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("unsaved-rundown");
  await page.getByTestId("unsaved-cancel").click();
  if ((await page.getByTestId("rundown-name").inputValue()) !== "Sunday Service") throw new Error("Cancel didn't keep the rundown");
  await page.getByTestId("rundown-row").nth(1).click();
  await page.getByTestId("unsaved-discard").click();
  await page.waitForFunction(() => document.querySelector('[data-testid="rundown-name"]')?.value !== "Sunday Service", null, { timeout: 3000 });
});
await open({ rundowns: sampleRundowns(), role: "operator", access: "operatorPcs" }, "#library");
await step("rundown editor (operator)", async () => {
  const tab = page.getByRole("tab", { name: /Rundowns/ });
  if (await tab.count()) await tab.click();
  await page.getByTestId("rundown-editor").waitFor({ timeout: 3000 });
});
await shot("rundown-editor-operator");

// Library ▸ Inputs: the list (one of each kind), a title picked with its live text.
await open({}, "#library");
await step("library inputs", async () => {
  await page.getByTestId("page-library").waitFor({ timeout: 3000 });
  await page.getByRole("tab", { name: /Inputs/ }).click();
  await page.getByTestId("input-list").getByRole("button", { name: /Speaker title/ }).click();
  await page.getByTestId("title-text").waitFor({ timeout: 3000 });
  await sleep(600);
});
await shot("library-inputs");
// Adding a title, then a Vesper screen.
await step("add title", async () => {
  await page.getByRole("button", { name: "+ Add input" }).click();
  const form = page.getByTestId("input-form");
  await form.waitFor({ timeout: 3000 });
  await form.getByRole("radio", { name: "Title" }).click();
  await page.locator("#in-name").fill("Welcome title");
  await page.locator("#in-text").fill("Welcome");
  await page.locator("#in-subtext").fill("We're glad you're here");
  await sleep(300);
  await shot("library-input-add-title");
  await form.getByRole("radio", { name: "Screen" }).click();
  await page.locator("#in-name").fill("");
  await form.getByRole("option", { name: /Main Projector/ }).click();
  await sleep(200);
  await shot("library-input-add-screen");
  await page.getByRole("button", { name: "Add input" }).last().click();
  await form.waitFor({ state: "detached", timeout: 3000 });
});
// Removing an input a scene shows: the server's 409 names the scene.
await step("input in use", async () => {
  await page.getByTestId("input-list").getByRole("button", { name: /^Logo/ }).click();
  await page.getByTestId("remove-input").click();
  await page.getByTestId("remove-input").click();
  await page.getByTestId("input-in-use").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("library-input-in-use");

// Library ▸ Scenes: the list with thumbnails, the editor with a layer picked.
await open({}, "#library");
await step("library scenes", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scene-list").getByRole("button", { name: /Slides \+ speaker/ }).click();
  await page.getByTestId("scene-editor").waitFor({ timeout: 3000 });
  await page.getByTestId("layer-list").getByRole("button", { name: /^Speaker box/ }).click();
  await sleep(800);
});
await shot("library-scene-editor");
// Dragging the picked layer (snaps), then a save the server refuses on that layer's rect.
await step("scene drag + field error", async () => {
  const box = await page.getByTestId("scene-canvas").locator(".box.sel").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 - 120, box.y + box.height / 2 + 60, { steps: 6 });
  await page.mouse.up();
  control.failNext = { path: "/transept/scenes/scene-pip", method: "PUT", status: 400, field: "layers[1].rect", message: "a layer's rectangle must show some of it in the frame" };
  await page.getByTestId("save-scene").click();
  await page.getByTestId("layer-props").getByRole("alert").first().waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("library-scene-field-error");
// A camera's own scene: read-only, duplicable.
await step("camera scene", async () => {
  await page.getByTestId("scene-list").getByRole("button", { name: /Pulpit/ }).first().click();
  // The draft the server refused is still unsaved: asked first.
  await page.getByTestId("unsaved-prompt").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("unsaved-scene");
  await page.getByTestId("unsaved-discard").click();
  await page.getByText("own scene").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("library-camera-scene");
// The global layers alone.
await step("global layers", async () => {
  await page.getByTestId("global-layers").getByRole("button", { name: "Edit" }).click();
  await page.getByTestId("scene-editor").getByRole("heading", { name: "Global layers" }).waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("library-global-layers");
// A scene from the collection naming an input this box doesn't have: "Input missing".
await step("scene input missing", async () => {
  const row = page.getByTestId("scene-list").getByRole("button", { name: /Campus welcome/ });
  await row.scrollIntoViewIfNeeded();
  await row.click();
  await page.getByTestId("scene-editor").waitFor({ timeout: 3000 });
  await page.getByTestId("scene-list").getByText("Input missing").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("library-scene-input-missing");
// An operator: scenes and titles are theirs to change (the collection's documents).
await open({ role: "operator", access: "operatorPcs" }, "#library");
await step("library operator", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scene-list").getByRole("button", { name: /Slides \+ speaker/ }).click();
  await page.getByTestId("scene-editor").waitFor({ timeout: 3000 });
  await page.getByTestId("save-scene").waitFor({ timeout: 3000 });
  await sleep(500);
});
await shot("library-operator");
// An operator adds a title (no other kinds).
await step("library operator add title", async () => {
  await page.getByRole("tab", { name: /Inputs/ }).click();
  await page.getByRole("button", { name: "+ Add title" }).click();
  await page.getByTestId("input-form").waitFor({ timeout: 3000 });
  if (await page.getByTestId("input-form").getByRole("radio", { name: "Colour" }).count()) throw new Error("an operator was offered other kinds");
  await sleep(300);
});
await shot("library-operator-add-title");

// The Switcher's Layers panel: program and preview made here (eye toggles), the global layers; a luma wipe.
await open({ switcher: { ...transeptControl().switcher, program: "scene-pip", preview: "scene-sermon", transition: { kind: "luma", durationMs: 1000, pattern: "in-wipe", invert: true } } }, "#switcher");
await step("switcher layers", async () => {
  await page.getByTestId("global-layer-toggles").waitFor({ timeout: 3000 });
  await videoLive(page);
});
await shot("switcher-layers-luma");

// Config ▸ Cameras (admin): the list with the first camera's connection and presets.
await open({}, "#switcher");
await step("config", async () => {
  await page.getByRole("radio", { name: "Config" }).click();
  await page.getByTestId("config-cameras").waitFor({ timeout: 3000 });
});
await settle(page, 300);
await shot("config-cameras");
// Adding a PTZOptics camera over VISCA TCP, its picture picked from the network sources.
await step("config add", async () => {
  await page.getByRole("button", { name: "Add camera" }).click();
  const form = page.getByTestId("camera-form");
  await form.waitFor({ timeout: 3000 });
  await page.locator("#cam-name").fill("Balcony");
  await form.getByRole("radio", { name: "PTZOptics" }).click();
  // Kept connected only when asked, and nothing to keep without a picture.
  const keep = page.getByTestId("camera-keep");
  if (!(await keep.isDisabled())) throw new Error("Keep connected can be turned on without a picture");
  await form.getByRole("option", { name: /PTZ-4 \(Balcony\)/ }).click();
  if ((await keep.getAttribute("aria-checked")) !== "false") throw new Error("Keep connected starts on");
  await keep.click();
  await form.getByRole("radio", { name: "VISCA" }).click();
  await page.locator("#cam-transport").selectOption("tcp");
  await page.locator("#cam-address").fill("192.0.2.14");
  await sleep(200);
  await shot("config-camera-add");
  // An address the server refuses (its error lands on the field).
  await page.locator("#cam-address").fill("balcony_cam.local");
  await page.getByRole("button", { name: "Add camera" }).last().click();
  await page.getByTestId("camera-form").getByRole("alert").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("config-camera-field-error");
  await page.locator("#cam-address").fill("192.0.2.14");
  await page.getByRole("button", { name: "Add camera" }).last().click();
  await page.getByTestId("camera-form").waitFor({ state: "detached", timeout: 3000 });
  if ((await page.getByTestId("camera-row").count()) !== 4) throw new Error("the camera added isn't listed");
});
// The Switcher's camera settings button opens Config ▸ Cameras with that camera.
await open({}, "#switcher");
await step("config from switcher", async () => {
  await page.getByRole("radio", { name: "Band" }).click();
  await page.getByRole("button", { name: "Camera settings (in Config)" }).click();
  await page.getByTestId("camera-connection").getByRole("heading", { name: "Band" }).waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-from-switcher");
// An operator: read-only.
await open({ role: "operator", access: "operatorPcs" }, "#config");
await step("config (operator)", () => page.getByTestId("cameras-readonly").waitFor({ timeout: 3000 }));
await shot("config-cameras-operator");
// Config ▸ Output, an operator: read-only.
await step("output (operator)", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("output-readonly").waitFor({ timeout: 3000 });
});
await shot("config-output-operator");
// Config ▸ Streaming, an operator: read-only.
await step("streaming (operator)", async () => {
  await page.getByTestId("section-streaming").click();
  await page.getByTestId("streaming-readonly").waitFor({ timeout: 3000 });
});
await shot("config-streaming-operator");

// Config ▸ Captions (admin): not set up, then both picked and saved; an operator read-only.
await open({}, "#config");
await step("captions setup", async () => {
  await page.getByTestId("section-captions").click();
  await page.getByTestId("config-captions").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-captions");
await step("captions setup saved", async () => {
  await page.getByTestId("config-captions").getByRole("radio", { name: "Both" }).click();
  await page.getByTestId("captions-lines").selectOption("3");
  await page.getByTestId("captions-save").click();
  await page.getByTestId("section-captions").getByText("Set up").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-captions-saved");
await open({ role: "operator", access: "operatorPcs", captions: liveCaptions("picture") }, "#config");
await step("captions setup (operator)", async () => {
  await page.getByTestId("section-captions").click();
  await page.getByTestId("captions-readonly").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-captions-operator");

// Config ▸ Output (admin): the format, then 4K picked (the GPU note warns) and the restart confirmation.
await open({}, "#config");
await step("output", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("config-output").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output");
// Its Multiview card: Scenes picked, saved at once.
await step("output multiview", async () => {
  const mv = page.getByTestId("config-multiview");
  await mv.scrollIntoViewIfNeeded();
  await mv.getByText("Scenes", { exact: true }).click();
  await page.waitForFunction(() => document.querySelector('[data-testid="config-multiview"] input[value="scenes"]')?.checked, null, { timeout: 3000 });
  if (control.multiviewLayout !== "scenes") throw new Error("the layout wasn't saved");
  await sleep(200);
});
await shot("config-multiview");
await step("output restart", async () => {
  await page.getByTestId("config-output").getByRole("radio", { name: /4K/ }).click();
  await page.getByTestId("output-save").click();
  await page.getByTestId("output-restart").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("config-output-restart");
  await page.getByTestId("output-restart").click();
  await page.getByTestId("output-restart").waitFor({ state: "detached", timeout: 3000 });
  if ((await page.getByTestId("format-chip").innerText()).trim() !== "2160p30") throw new Error("the format saved isn't on the top bar");
});
// The format set differs from the one the engine runs at; the engine on the processor.
await open({ format: { resolution: "1280x720", fps: "30" }, runningFormat: { resolution: "1920x1080", fps: "30" }, compositor: "cpu (no hardware graphics adapter)" }, "#config");
await step("output differs", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("format-differs").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output-differs");
// The server refuses the change while live (409): its words in the lock banner.
await open({ formatLocked: "the output can't change while Transept is streaming or recording; stop both first" }, "#config");
await step("output locked", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("config-output").getByRole("radio", { name: /HD 720/ }).click();
  await page.getByTestId("output-save").click();
  await page.getByTestId("output-restart").click();
  await page.getByTestId("config-lock").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output-locked");
// The vertical version turned on: the toggle, the 9:16 frame beside the program's, the chip.
await open({}, "#config");
await step("output vertical", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("vertical-toggle").locator("input").check();
  await page.getByTestId("format-chip").getByText("+ vertical").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output-vertical");
await step("output vertical separate", async () => {
  await page.getByTestId("vertical-mode").getByText("Switched on its own").click();
  await page.getByTestId("vertical-mode").locator("label.on").getByText("Switched on its own").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output-vertical-separate");
// A vertical program: the toggle can't be on (it stays set, shown off).
await open({ format: { resolution: "1080x1920", fps: "30" }, vertical: { ...transeptControl().vertical, enabled: true } }, "#config");
await step("output vertical program", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("config-output").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-output-vertical-program");

// The Switcher with the vertical version following program (the default): its Program alone.
await open({ vertical: { ...transeptControl().vertical, enabled: true } }, "#switcher");
await step("switcher vertical follow", async () => {
  await page.getByTestId("vertical-follows").waitFor({ timeout: 3000 });
  await page.locator('[data-testid="monitor-vertProgram"] canvas:not(.hidden)').waitFor({ timeout: 5000 });
  await sleep(300);
});
await shot("switcher-vertical-follow");
// Switched on its own: its 9:16 Preview and Program, Cut and Take.
const verticalOn = { vertical: { ...transeptControl().vertical, enabled: true, mode: "separate" } };
await open(verticalOn, "#switcher");
await step("switcher vertical", async () => {
  await page.getByTestId("vertical-pair").waitFor({ timeout: 3000 });
  await videoLive(page);
  await page.locator('[data-testid="monitor-vertProgram"] canvas:not(.hidden)').waitFor({ timeout: 5000 });
});
await shot("switcher-vertical");
await step("vertical cut", async () => {
  await page.getByTestId("vertical-cut").click();
  await page.getByTestId("monitor-vertProgram").getByText("Pulpit").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("switcher-vertical-cut");
// Library ▸ Scenes: the scene's vertical framing, a layer moved by hand.
await open(verticalOn, "#library");
await step("vertical framing", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scene-list").getByRole("button", { name: /Slides \+ speaker/ }).click();
  await page.getByTestId("framing-switch").getByRole("radio", { name: "Vertical" }).click();
  await page.getByTestId("vertical-framing").waitFor({ timeout: 3000 });
  await page.getByTestId("vertical-framing").getByRole("button", { name: /Speaker box/ }).click();
  await sleep(300);
});
await shot("library-vertical-framing");
await step("vertical framing moved", async () => {
  // Its left edge pulled in (it showed a sliver at the frame's edge), its picture panned.
  const handle = await page.getByTestId("vertical-canvas").locator(".box.sel .handle.w").boundingBox();
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(handle.x - 160, handle.y + handle.height / 2, { steps: 6 });
  await page.mouse.up();
  await page.getByTestId("framing-pan").fill("300");
  await page.getByTestId("save-framing").click();
  await page.getByTestId("save-framing").getByText("Saved").waitFor({ timeout: 3000 });
  await sleep(300);
});
await shot("library-vertical-framing-placed");
// Following program: the framing says it isn't used meanwhile.
await open({ vertical: { ...transeptControl().vertical, enabled: true } }, "#library");
await step("vertical framing (following)", async () => {
  await page.getByRole("tab", { name: /Scenes/ }).click();
  await page.getByTestId("scene-list").getByRole("button", { name: /Slides \+ speaker/ }).click();
  await page.getByTestId("framing-switch").getByRole("radio", { name: "Vertical" }).click();
  await page.getByTestId("framing-follow-note").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("library-vertical-framing-follow");

// The stream mix: the Switcher's strip with its meters (a static meters event), a fader moved
// and a solo cleared; Config ▸ Stream sound (admin, then an operator's read-only view).
await open({}, "#switcher");
await step("stream mix", async () => {
  await page.getByTestId("mix-strip-master").waitFor({ timeout: 3000 });
  await page.getByTestId("mix-solo").waitFor({ timeout: 3000 });
  await page.waitForFunction(() => {
    const bar = document.querySelector('[data-testid="mix-strip-card"] .bar.peak');
    return bar && bar.style.clipPath && !bar.style.clipPath.startsWith("inset(100%");
  }, null, { timeout: 3000 });
  await settle(page, 300);
});
await shot("switcher-stream-mix");
await step("stream mix fader", async () => {
  await page.getByTestId("mix-fader-vesper").fill("58");
  await page.getByTestId("mix-strip-vesper").getByText("−10.0 dB").waitFor({ timeout: 3000 });
  await page.getByTestId("mix-solo").getByRole("button", { name: "Clear" }).click();
  await page.getByTestId("mix-solo").waitFor({ state: "detached", timeout: 3000 });
  await settle(page, 300);
});
await shot("switcher-stream-mix-moved");
// The headphones on (the soloed sources: the mocked socket's chunks say solo), then the strip
// widened with the divider (kept across a reload).
await step("headphones", async () => {
  await page.getByTestId("mix-phones-button").click();
  await page.getByTestId("mix-phones-hearing").getByText("Solo").waitFor({ timeout: 3000 });
  await settle(page, 200);
});
await shot("switcher-mix-headphones");
await step("mix divider", async () => {
  const bar = page.getByRole("separator", { name: "Resize the stream mix" });
  const box = await bar.boundingBox();
  await page.mouse.move(box.x + 1, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 1 + (w > 1500 ? 260 : 160), box.y + box.height / 2, { steps: 8 });
  await page.mouse.up();
  await page.reload();
  await settle(page, 800);
  await page.getByTestId("mix-strip-master").waitFor({ timeout: 3000 });
});
await shot("switcher-mix-wider");
await step("mix divider reset", async () => {
  await page.getByRole("separator", { name: "Resize the stream mix" }).dblclick();
  await settle(page, 300);
});
// Mixed in Cantor: the strip shows the desk's channels and its Stream bus, no solos.
await open({ cantorMix: cantorMix() }, "#switcher");
await step("stream mix in Cantor", async () => {
  await page.getByTestId("mix-cantor").waitFor({ timeout: 3000 });
  await page.getByTestId("mix-strip-desk:31").waitFor({ timeout: 3000 });
  await page.getByTestId("mix-fader-desk:1").fill("58");
  await page.getByTestId("mix-strip-desk:1").getByText("−10.0 dB").waitFor({ timeout: 3000 });
  if (await page.getByTestId("mix-strip-desk:1").getByRole("button", { name: /Solo/ }).count()) throw new Error("a solo in Cantor's strip");
  await page.waitForFunction(() => {
    const bar = document.querySelector('[data-testid="mix-strip-desk:31"] .bar.peak');
    return bar && bar.style.clipPath && !bar.style.clipPath.startsWith("inset(100%");
  }, null, { timeout: 3000 });
  await settle(page, 300);
});
await shot("switcher-stream-mix-cantor");
await open({ cantorMix: undefined }, "#config");
await step("stream sound", async () => {
  await page.getByTestId("section-sound").click();
  await page.getByTestId("config-sound").waitFor({ timeout: 3000 });
  await settle(page, 300);
});
await shot("config-sound");
await step("the output limiter, off until turned on", async () => {
  const row = page.getByTestId("sound-output-limiter");
  if (await page.getByTestId("limiter-ceiling").count()) throw new Error("the output limiter is on by itself");
  await row.getByRole("switch").click();
  await page.getByTestId("limiter-ceiling").fill("-3");
  await page.getByTestId("limiter-ceiling").press("Enter");
  await row.scrollIntoViewIfNeeded();
  await settle(page, 300);
});
await shot("config-sound-limiter");
// Mixed in Cantor: the note, and the vertical version's desk bus chosen.
await open({ cantorMix: cantorMix() }, "#config");
await step("stream sound in Cantor", async () => {
  await page.getByTestId("section-sound").click();
  await page.getByTestId("sound-in-cantor").waitFor({ timeout: 3000 });
  await page.getByTestId("sound-cantor-vertical").getByRole("combobox").selectOption("matrix:2");
  await page.waitForFunction(() => document.querySelector('[data-testid="sound-cantor-vertical"] select')?.value === "matrix:2", null, { timeout: 3000 });
  await settle(page, 300);
});
await shot("config-sound-cantor");
await open({ role: "operator", access: "operatorPcs", cantorMix: undefined }, "#config");
await step("stream sound (operator)", async () => {
  await page.getByTestId("section-sound").click();
  await page.getByTestId("sound-readonly").waitFor({ timeout: 3000 });
});
await shot("config-sound-operator");

// The top bar's format chip opens the format dialog (admin), then 60 fps picked and Use: the restart asked in the footer.
await open({}, "#switcher");
await step("format dialog", async () => {
  await page.getByTestId("format-chip").click();
  await page.getByTestId("format-dialog").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("format-dialog");
await step("format dialog restart", async () => {
  await page.getByTestId("format-dialog").getByRole("radio", { name: "60", exact: true }).click();
  await page.getByTestId("format-use").click();
  await page.getByTestId("format-restart").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("format-dialog-restart");
  await page.getByRole("button", { name: "Cancel" }).click();
});
// An operator: the dialog read-only.
await open({ role: "operator", access: "operatorPcs" }, "#switcher");
await step("format dialog (operator)", async () => {
  await page.getByTestId("format-chip").click();
  await page.getByTestId("format-dialog").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("format-dialog-operator");

// ---- Streams and recording.
const dests = transeptControl().destinations;
const ago = (s) => Date.now() - s * 1000;
const showPanel = async () => {
  await page.getByTestId("stream-panel").scrollIntoViewIfNeeded();
  await sleep(300);
};
// The Stream & record panel, nothing going out (YouTube and Website ticked; Facebook has no key).
await open({}, "#switcher");
await step("stream idle", async () => {
  await page.getByTestId("go-live").waitFor({ timeout: 3000 });
  await showPanel();
});
await shot("stream-idle");
// Go live is held (a click alone does nothing).
await step("go live hold", async () => {
  const box = await page.getByTestId("go-live").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await sleep(260);
  await shot("stream-go-live-hold");
  await sleep(500);
  await page.mouse.up();
  await page.getByTestId("end-stream").waitFor({ timeout: 3000 });
  await page.getByTestId("stop-recording").waitFor({ timeout: 3000 });
});
// Live: YouTube fine with its backup ingest, Website reconnecting with an alert, the recording running.
const liveState = () => ({
  live: [
    liveStream(dests[0], { state: "live", startedMs: ago(1930), durationS: 1930, sentKbps: 6180, bytes: 1.4e9, backup: { state: "live", health: "ok", sentKbps: 6150, videoKbps: 6000, targetKbps: 6000, dropped: 0, skippedPictures: 0, reconnects: 0, bytes: 1.4e9 } }),
    liveStream(dests[1], { state: "reconnecting", health: "error", error: "Connection refused by live.example.org", startedMs: ago(1925), durationS: 1925, sentKbps: 0, dropped: 214, reconnects: 3, bytes: 0.9e9 }),
  ],
  alerts: [{ level: "error", about: "dest-web", text: "Not sending for 40 s: connection refused by live.example.org", sinceMs: ago(40) }],
});
await open({ ...liveState(), recording: recordingNow(transeptControl(), { startedMs: ago(1925), durationS: 1925, bytes: 2.9e9 }) }, "#switcher");
await step("stream live", async () => {
  await page.getByTestId("stream-alerts").waitFor({ timeout: 3000 });
  await showPanel();
});
await shot("stream-live-reconnecting");
// Ending the stream asks first.
await step("end stream confirm", async () => {
  await page.getByTestId("end-stream").click();
  await page.getByTestId("confirm-end-stream").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("stream-end-confirm");
  await page.getByTestId("confirm-end-stream").click();
  await page.getByTestId("go-live").waitFor({ timeout: 3000 });
});
// Recording with each camera on its own (ISO), paused, the disk low; not streaming.
{
  const c = transeptControl();
  c.recordingSettings = { ...c.recordingSettings, iso: true };
  await open(
    { recordingSettings: c.recordingSettings, freeBytes: 38e9, recording: recordingNow(c, { startedMs: ago(3000), durationS: 2710, bytes: 6.1e9, isos: recordingNow(c).isos.map((i) => ({ ...i, bytes: 5.8e9 })) }) },
    "#switcher",
  );
}
await step("recording iso", async () => {
  await page.getByTestId("recording-card").getByText("cameras (ISO)").waitFor({ timeout: 3000 });
  await showPanel();
});
await shot("stream-recording-iso");
// The machine can't keep up: the cameras' files give way, said so; then that it is over.
for (const [name, isoPictures, level, text] of [
  ["half", "half", "warning", "Camera recordings use fewer pictures so the stream keeps up"],
  ["over", "all", "ok", "Camera recordings have every picture again"],
]) {
  const c = transeptControl();
  c.recordingSettings = { ...c.recordingSettings, iso: true, isoInputs: ["in-lyrics"] };
  const recording = recordingNow(c, { startedMs: ago(3000), durationS: 2990, bytes: 6.1e9, isoPictures });
  await open({ ...liveState(), alerts: [{ level, about: "recording", text, sinceMs: ago(24) }], recordingSettings: c.recordingSettings, recording }, "#switcher");
  await step(`recording gives way: ${name}`, async () => {
    await page.getByTestId("stream-alerts").getByText(text).waitFor({ timeout: 3000 });
    await showPanel();
  });
  await shot(`stream-recording-gives-way-${name}`);
}
// The switcher starting: scenes, Cut and Take are grey, and say why.
await open({ starting: true }, "#switcher");
await step("switcher starting", async () => {
  await page.getByTestId("switcher-starting").waitFor({ timeout: 3000 });
  const cut = page.getByTestId("transition-bar").getByRole("button", { name: "Cut", exact: true });
  if (!(await cut.isDisabled())) throw new Error("Cut can be pressed while the switcher starts");
  if ((await cut.getAttribute("title")) !== "The switcher is starting") throw new Error("Cut doesn't say why it is grey");
});
await shot("switcher-starting");
await open({ recordingSettings: { ...transeptControl().recordingSettings, iso: true }, recording: recordingNow({ ...transeptControl(), recordingSettings: { ...transeptControl().recordingSettings, iso: true } }, { startedMs: ago(3000), durationS: 2710, bytes: 6.1e9 }) }, "#switcher");
await step("recording again", () => showPanel());
await step("recording paused", async () => {
  await page.getByTestId("pause-recording").click();
  await page.getByTestId("recording-card").getByText("PAUSED").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("stream-recording-paused");
// Under ten minutes of recording left on the disk: the warning.
{
  const c = transeptControl();
  await open({ freeBytes: 3.6e9, recording: recordingNow(c, { startedMs: ago(1200), durationS: 1200, bytes: 2.4e9 }) }, "#switcher");
}
await step("disk low", async () => {
  await page.getByTestId("disk-warn").waitFor({ timeout: 3000 });
  await showPanel();
});
await shot("stream-disk-low");

// The top bar's chips: ON AIR (all well) and REC with their times; the window's title; a click opens Config.
await open({ live: [liveState().live[0]], recording: recordingNow(transeptControl(), { startedMs: ago(1925), durationS: 1925, bytes: 2.9e9 }) }, "#switcher");
await step("top bar on air", async () => {
  await page.getByTestId("air-chip").getByText("ON AIR 32:").waitFor({ timeout: 3000 });
  await page.getByTestId("rec-chip").getByText("REC 32:").waitFor({ timeout: 3000 });
  await page.waitForFunction(() => /^Vesper Transept — .+ · ON AIR$/.test(document.title), null, { timeout: 3000 });
  await videoLive(page);
});
await shot("topbar-on-air");
await step("chips open config", async () => {
  await page.getByTestId("air-chip").click();
  await page.getByTestId("config-streaming").waitFor({ timeout: 3000 });
  await page.getByTestId("rec-chip").click();
  await page.getByTestId("config-recording").waitFor({ timeout: 3000 });
});
// Off air: the title loses ON AIR.
await open({}, "#switcher");
await step("title off air", async () => {
  await page.waitForFunction(() => document.title.startsWith("Vesper Transept — ") && !document.title.includes("ON AIR"), null, { timeout: 3000 });
  if (await page.getByTestId("air-chip").count()) throw new Error("ON AIR shown off air");
});

// Config ▸ Streaming (admin): the destinations, a key set (only its last 4), Facebook without one.
await open({}, "#config");
await step("config streaming", async () => {
  await page.getByTestId("section-streaming").click();
  await page.getByTestId("config-streaming").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-streaming");
// Editing YouTube: the key kept shows as Set ••••k3x9 with Replace and Remove.
await step("edit destination", async () => {
  await page.getByTestId("dest-row").first().getByRole("button", { name: "Edit" }).click();
  await page.getByTestId("key-kept").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("config-streaming-edit-key");
  await page.getByRole("button", { name: "Cancel" }).click();
});
// Adding a YouTube destination: the key pasted (never shown), the sign-in note.
await step("add youtube", async () => {
  await page.getByTestId("dest-add").click();
  await page.getByTestId("youtube-note").waitFor({ timeout: 3000 });
  await page.locator("#dest-name").fill("YouTube (second channel)");
  await page.getByTestId("key-input").fill("wxyz-1234-abcd-9f2q");
  await sleep(200);
  await shot("config-streaming-add-youtube");
  await page.getByTestId("dest-save").click();
  await page.getByTestId("dest-form").waitFor({ state: "detached", timeout: 3000 });
  if ((await page.getByTestId("dest-row").count()) !== 4) throw new Error("the destination added isn't listed");
  if (!(await page.getByTestId("dest-row").last().getByTestId("dest-key").innerText()).includes("••••9f2q")) throw new Error("the new key's last 4 aren't shown");
});
// Config ▸ Streaming while live: a live destination can't change.
await open(liveState(), "#config");
await step("config streaming live", async () => {
  await page.getByTestId("section-streaming").click();
  await page.getByTestId("config-lock").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-streaming-live");

// The vertical version on: a destination sending it (Shorts), and the recording's vertical file.
const vOn = { vertical: { ...transeptControl().vertical, enabled: true } };
await open(vOn, "#config");
await step("config streaming vertical", async () => {
  await page.getByTestId("section-streaming").click();
  await page.getByTestId("dest-add").click();
  await page.getByTestId("dest-mix").getByRole("radio", { name: /Vertical/ }).click();
  await page.locator("#dest-name").fill("Shorts");
  await sleep(200);
});
await shot("config-streaming-vertical");
await open(vOn, "#config");
await step("config recording vertical", async () => {
  await page.getByTestId("section-recording").click();
  await page.getByTestId("rec-files").waitFor({ timeout: 3000 });
  await page.getByTestId("rec-vertical").click();
  await sleep(200);
});
await shot("config-recording-vertical");

// Config ▸ Recording (admin): the settings, ISO on, the recordings list.
await open({}, "#config");
await step("config recording", async () => {
  await page.getByTestId("section-recording").click();
  await page.getByTestId("rec-files").waitFor({ timeout: 3000 });
  await page.getByTestId("rec-iso").click();
  const ticks = page.getByTestId("rec-isos").getByRole("checkbox");
  await ticks.nth(1).click();
  await page.getByTestId("rec-isos").getByRole("checkbox", { name: "Lyrics screen" }).click();
  await sleep(200);
});
await shot("config-recording");
// Another section with the change unsaved: asked first; Save saves and goes.
await step("config unsaved", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("unsaved-prompt").waitFor({ timeout: 3000 });
  await sleep(200);
  await shot("unsaved-config");
  await page.getByTestId("unsaved-save").click();
  await page.getByTestId("config-output").waitFor({ timeout: 3000 });
  const saved = control.recordingSettings;
  if (!saved.iso || saved.isoWithout?.length !== 1 || saved.isoInputs?.[0] !== "in-lyrics") throw new Error("Save didn't save the recording settings");
});
// An operator: read-only.
await open({ role: "operator", access: "operatorPcs" }, "#config");
await step("config recording (operator)", async () => {
  await page.getByTestId("section-recording").click();
  await page.getByTestId("recording-readonly").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("config-recording-operator");

// The format locked while live: Config ▸ Output and the format dialog.
await open({ ...liveState(), recording: recordingNow(transeptControl(), { durationS: 1925 }) }, "#config");
await step("format lock while live", async () => {
  await page.getByTestId("section-output").click();
  await page.getByTestId("config-lock").getByText("streaming and recording").waitFor({ timeout: 3000 });
  if (!(await page.getByTestId("output-save").isDisabled())) throw new Error("Use this format isn't disabled while live");
  await sleep(200);
});
await shot("config-output-live");
await step("format dialog while live", async () => {
  await page.getByTestId("format-chip").click();
  await page.getByTestId("format-lock").waitFor({ timeout: 3000 });
  await sleep(200);
});
await shot("format-dialog-live");

// Transept off: an admin may turn it on, an operator is told who can.
await open({ enabled: false }, "#switcher");
await step("off (admin)", () => page.getByTestId("state-off").getByRole("button", { name: "Turn on" }).waitFor({ timeout: 3000 }));
await shot("off-admin");
await step("turn on", async () => {
  await page.getByRole("button", { name: "Turn on" }).click();
  await page.getByTestId("switcher").waitFor({ timeout: 3000 });
});
await open({ enabled: false, role: "operator", access: "operatorPcs" }, "#switcher");
await step("off (operator)", () => page.getByTestId("state-off").waitFor({ timeout: 3000 }));
await shot("off-operator");

// A viewer: not allowed (a site with user accounts offers a sign-in).
await open({ role: "viewer", access: "users" }, "#switcher");
await step("not allowed (users)", () => page.getByRole("button", { name: "Sign in" }).waitFor({ timeout: 3000 }));
await shot("not-allowed");
await open({ role: "viewer", access: "operatorPcs" }, "#switcher");
await step("not allowed (PC role)", () => page.getByTestId("state-notAllowed").waitFor({ timeout: 3000 }));
await shot("not-allowed-pc");

// The connection lost while on the Switcher page.
await open({}, "#switcher");
stub.setMode("down");
await step("reconnecting", () => page.getByTestId("reconnecting").waitFor({ timeout: 5000 }));
await sleep(300);
await shot("reconnecting");
stub.setMode("local");

// Config ▸ Controllers: the browser build's note, then a tab with a stand-in for the desktop
// shell (`__TAURI_INTERNALS__`): a made-up Stream Deck MK.2 and a MIDI pad controller, this
// computer's mappings seeded (inputs with tally, cut, auto, fade to black, a preset, go live,
// record, captions, a global layer, a page key). The stand-in records the key faces sent to the
// deck and the shots check the tally; a key pressed (cut) reaches the server; fade to black
// held on the deck shows its amber ring and goes after the hold; a key's editor, and a MIDI
// pad learned. Made-up serial numbers and names only.
await open({}, "#config");
await step("controllers (browser)", async () => {
  await page.getByTestId("section-controllers").click();
  await page.getByTestId("controllers-web").waitFor({ timeout: 3000 });
});
await settle(page, 300);
await shot("config-controllers-web");
{
  const MK2 = { id: "0080-SYNTHMK2001", model: "Stream Deck MK.2", productId: 0x80, serial: "SYNTHMK2001", cols: 5, rows: 3, buttons: 0, keyPx: 72 };
  const SNAPSHOT = { decks: [MK2], midi: [{ name: "Example Pads MIDI 1", feedback: true, listening: true }], deckProblem: null, midiProblem: null };
  const CONFIG = {
    version: 1,
    decks: {
      [MK2.id]: {
        model: MK2.model,
        pages: [
          {
            0: { action: { type: "previewInput", index: 0 } },
            1: { action: { type: "previewInput", index: 1 } },
            2: { action: { type: "previewInput", index: 2 } },
            3: { action: { type: "scenePreview", scene: "scene-sermon" } },
            4: { action: { type: "live", op: "toggle" } },
            5: { action: { type: "cut" }, color: "#5a5f6b" },
            6: { action: { type: "auto" } },
            7: { action: { type: "ftb" } },
            8: { action: { type: "preset", camera: null, number: 1 } },
            9: { action: { type: "record", op: "toggle" } },
            10: { action: { type: "captions", op: "toggle" } },
            11: { action: { type: "globalLayer", id: 1, op: "toggle" } },
            12: { action: { type: "globalLayer", id: 2, op: "toggle" } },
            14: { action: { type: "page", op: "next" } },
          },
          {},
        ],
      },
    },
    midi: [{ port: "Example Pads MIDI 1", kind: "note", channel: 10, number: 36, binding: { action: { type: "cut" } } }],
  };
  const tab = await context.newPage();
  await tab.addInitScript(
    ({ snapshot, config }) => {
      localStorage.setItem("transept.pref.controllers", JSON.stringify(config));
      const callbacks = new Map();
      const listeners = [];
      let next = 1;
      window.__deckCalls = [];
      window.__emit = (event, payload) => {
        for (const l of listeners) if (l.event === event) callbacks.get(l.handler)?.({ event, id: 0, payload });
      };
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
        transformCallback: (cb) => {
          const id = next++;
          callbacks.set(id, cb);
          return id;
        },
        invoke: async (cmd, args) => {
          if (cmd === "discover_servers") return [];
          if (cmd === "launcher_app_key") return null;
          if (cmd === "plugin:event|listen") {
            listeners.push({ event: args.event, handler: args.handler });
            return listeners.length;
          }
          if (cmd === "plugin:event|unlisten") return null;
          if (cmd === "controllers_list") return snapshot;
          if (cmd === "streamdeck_set_keys" || cmd === "streamdeck_brightness" || cmd === "midi_send" || cmd === "midi_listen") {
            window.__deckCalls.push({ cmd, ...args });
            return null;
          }
          throw new Error(`${cmd}: not in the shots`);
        },
      };
    },
    { snapshot: SNAPSHOT, config: CONFIG },
  );
  const tabShot = (name) => shotOf(tab, name);
  watch(tab);
  const lastFaces = () => tab.evaluate(() => window.__deckCalls.filter((c) => c.cmd === "streamdeck_set_keys").pop()?.keys ?? []);
  try {
    Object.assign(control, transeptControl());
    await tab.goto(stub.url + "/#config");
    await tab.locator("#addr").fill(stub.url);
    await tab.getByRole("button", { name: "Connect", exact: true }).click();
    await tab.getByTestId("page-config").waitFor({ timeout: 15_000 });
    await settle(tab, 800);
    await step("controllers: the deck", async () => {
      await tab.getByTestId("section-controllers").click();
      await tab.getByTestId("controllers-deck").waitFor({ timeout: 5000 });
      await settle(tab, 500);
      const keys = await lastFaces();
      if (keys.length !== 15) throw new Error("the deck's keys were not sent");
      // Program is scene-2 (input 2), preview scene-1 (input 1).
      if (keys[1].highlight !== "live" || keys[0].highlight !== "active") throw new Error(`no tally on the deck: ${keys[0].highlight} ${keys[1].highlight}`);
      if (keys[11].highlight !== "active" || keys[12].highlight !== "none") throw new Error("the global layers' keys don't follow them");
      if (keys[7].detail !== "Hold") throw new Error("fade to black's key doesn't say Hold");
    });
    await tabShot("config-controllers");
    await step("controllers: a cut from the deck", async () => {
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0080-SYNTHMK2001", key: 5, down: true }));
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0080-SYNTHMK2001", key: 5, down: false }));
      await settle(tab, 600);
      if (control.switcher.program !== "scene-1") throw new Error(`the cut didn't reach the server (program ${control.switcher.program})`);
      const keys = await lastFaces();
      if (keys[0].highlight !== "live" || keys[1].highlight !== "active") throw new Error("the tally didn't follow the cut");
    });
    await step("controllers: fade to black held", async () => {
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0080-SYNTHMK2001", key: 7, down: true }));
      await sleep(150);
      const keys = await lastFaces();
      if (keys[7].highlight !== "flash" || keys[7].ring !== "#f5a623") throw new Error("the hold shows no amber ring");
      if (control.switcher.ftb) throw new Error("fade to black went before the hold");
      await tabShot("config-controllers-hold");
      await sleep(600);
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0080-SYNTHMK2001", key: 7, down: false }));
      await settle(tab, 400);
      if (!control.switcher.ftb) throw new Error("fade to black didn't go after the hold");
    });
    await tabShot("config-controllers-ftb");
    await step("controllers: a key's action", async () => {
      await tab.getByRole("button", { name: /^Key 9:/ }).click();
      await settle(tab, 300);
      await tab.getByTestId("controller-action").first().scrollIntoViewIfNeeded();
    });
    await tabShot("config-controllers-key");
    await step("controllers: learn a MIDI pad", async () => {
      await tab.getByTestId("controllers-learn").click();
      await settle(tab, 100);
      await tab.evaluate(() => window.__emit("midi-message", { port: "Example Pads MIDI 1", message: { kind: "noteOn", channel: 10, number: 38, value: 100 } }));
      await settle(tab, 300);
      if ((await tab.getByTestId("controllers-midi").locator(".mrow").count()) !== 2) throw new Error("the MIDI pad wasn't learned");
      await tab.getByTestId("controllers-midi").scrollIntoViewIfNeeded();
    });
    await tabShot("config-controllers-midi");
  } finally {
    watch(page);
    await tab.close();
  }
}

await context.close();

// No WebCodecs (as WebKitGTK without its H.264 plugin falls back): JPEG and the note.
const ctx2 = await browser.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: 1 });
await ctx2.addInitScript(() => {
  delete globalThis.VideoDecoder;
  Object.defineProperty(navigator, "platform", { get: () => "Linux x86_64" });
});
const p2 = await ctx2.newPage();
watch(p2);
p2.on("pageerror", (e) => console.error(`[${w}] page error: ${e.message}`));
await mockVideo(p2);
Object.assign(control, transeptControl());
await step("jpeg fallback", async () => {
  await p2.goto(`${stub.url}/#switcher`);
  await settle(p2, 600);
  await p2.getByTestId("video-note").waitFor({ timeout: 3000 });
  await videoLive(p2);
});
await shotOf(p2, "jpeg-fallback");
await ctx2.close();

await browser.close();
await stub.close();
await finish();
