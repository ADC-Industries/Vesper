import { describe, expect, it } from "vitest";
import type { CameraStatus, TranseptCameraEntry, TranseptScene } from "$protocol";
import {
  FTB_HOLD_MS,
  Hold,
  TbarSender,
  Throttle,
  cameraStatus,
  canMove,
  canOperate,
  durationOptions,
  durationText,
  isTyping,
  keyAction,
  kindFor,
  kindGroup,
  lumaPattern,
  presetLabel,
  sceneBus,
  sceneCamera,
  sceneName,
  sceneTally,
  speedValue,
  takeDetail,
  tbarKeyEnds,
  tbarRelease,
  tbarShown,
  tallyOf,
} from "./switcher";

describe("keys", () => {
  const on = (key: string, more: Partial<Parameters<typeof keyAction>[0]> = {}) => keyAction({ key, tag: "BODY", ...more });

  it("Space cuts, Enter takes, 1–9 put scene N on preview", () => {
    expect(on(" ")).toEqual({ kind: "cut" });
    expect(on("Enter")).toEqual({ kind: "take" });
    expect(on("1")).toEqual({ kind: "preview", index: 0 });
    expect(on("9")).toEqual({ kind: "preview", index: 8 });
    expect(on("0")).toBeNull();
    expect(on("a")).toBeNull();
  });

  it("Space never cuts while a text field or a select has the focus", () => {
    expect(on(" ", { tag: "INPUT", type: "text" })).toBeNull();
    expect(on(" ", { tag: "INPUT" })).toBeNull();
    expect(on(" ", { tag: "INPUT", type: "search" })).toBeNull();
    expect(on(" ", { tag: "INPUT", type: "number" })).toBeNull();
    expect(on(" ", { tag: "TEXTAREA" })).toBeNull();
    expect(on(" ", { tag: "SELECT" })).toBeNull();
    expect(on(" ", { tag: "DIV", editable: true })).toBeNull();
    expect(on("Enter", { tag: "INPUT", type: "text" })).toBeNull();
    expect(on("3", { tag: "INPUT", type: "text" })).toBeNull();
  });

  it("works with the focus on a button or the T-bar", () => {
    expect(on(" ", { tag: "BUTTON" })).toEqual({ kind: "cut" });
    expect(on(" ", { tag: "INPUT", type: "range" })).toEqual({ kind: "cut" });
    expect(on("Enter", { tag: "INPUT", type: "checkbox" })).toEqual({ kind: "take" });
  });

  it("nothing with a modifier, in a dialog, or from a held key", () => {
    expect(on(" ", { ctrl: true })).toBeNull();
    expect(on("Enter", { meta: true })).toBeNull();
    expect(on("2", { alt: true })).toBeNull();
    expect(on(" ", { inDialog: true })).toBeNull();
    expect(on(" ", { repeat: true })).toBeNull();
    expect(on("Enter", { repeat: true })).toBeNull();
  });

  it("isTyping", () => {
    expect(isTyping({ tag: "input", type: "TEXT" })).toBe(true);
    expect(isTyping({ tag: "button" })).toBe(false);
  });
});

describe("fade to black hold", () => {
  it("fires once after the hold, not before", () => {
    const h = new Hold();
    h.press(1000);
    expect(h.holding).toBe(true);
    expect(h.tick(1000 + FTB_HOLD_MS / 2)).toEqual({ progress: 0.5, fire: false });
    expect(h.tick(1000 + FTB_HOLD_MS - 1).fire).toBe(false);
    expect(h.tick(1000 + FTB_HOLD_MS)).toEqual({ progress: 1, fire: true });
    expect(h.tick(1000 + FTB_HOLD_MS + 100)).toEqual({ progress: 1, fire: false });
    expect(h.holding).toBe(false);
    expect(h.release()).toBe(true);
  });

  it("a release before the end cancels it (a click never fades)", () => {
    const h = new Hold(500);
    h.press(0);
    expect(h.tick(120).fire).toBe(false);
    expect(h.release()).toBe(false);
    expect(h.tick(10_000)).toEqual({ progress: 0, fire: false });
  });

  it("holds ~0.5 s", () => {
    expect(FTB_HOLD_MS).toBeGreaterThanOrEqual(400);
    expect(FTB_HOLD_MS).toBeLessThanOrEqual(700);
  });
});

describe("T-bar", () => {
  it("let go from halfway on completes, short of it goes back (as the server)", () => {
    expect(tbarRelease(0.49)).toBe("back");
    expect(tbarRelease(0.5)).toBe("complete");
    expect(tbarRelease(1)).toBe("complete");
  });

  it("shows the hand's position while dragging, else the server's", () => {
    expect(tbarShown(0.3, { position: 0.8 })).toBe(0.3);
    expect(tbarShown(null, { position: 0.8 })).toBe(0.8);
    expect(tbarShown(null, undefined)).toBe(0);
  });

  it("sends at most one move per interval and keeps the newest", () => {
    const t = new Throttle<number>(40);
    expect(t.push(0.1, 0)).toBe(0.1);
    expect(t.push(0.2, 10)).toBeNull();
    expect(t.push(0.3, 20)).toBeNull();
    expect(t.due(30)).toBeNull();
    expect(t.due(40)).toBe(0.3);
    expect(t.due(100)).toBeNull();
    expect(t.push(0.4, 100)).toBe(0.4);
    t.push(0.5, 110);
    t.clear();
    expect(t.due(200)).toBeNull();
  });
});

describe("T-bar sender", () => {
  /** A fake server: records each request when it starts and finishes, slowest first. */
  function fake() {
    const log: string[] = [];
    let delay = 30;
    const send = async (p: number, r: boolean) => {
      const name = `${p}${r ? " release" : ""}`;
      log.push(`start ${name}`);
      await new Promise((ok) => setTimeout(ok, (delay = Math.max(0, delay - 10))));
      log.push(`end ${name}`);
    };
    return { log, send };
  }

  it("sends each request after the one before, the release last", async () => {
    const { log, send } = fake();
    const s = new TbarSender(send);
    void s.move(0.2);
    void s.move(0.36);
    await s.release(0.38);
    expect(log).toEqual(["start 0.2", "end 0.2", "start 0.36", "end 0.36", "start 0.38 release", "end 0.38 release"]);
  });

  it("skips the release when the last move already reached the end", async () => {
    const { log, send } = fake();
    const s = new TbarSender(send);
    void s.move(0.8);
    void s.move(1);
    await s.release(1);
    expect(log).toEqual(["start 0.8", "end 0.8", "start 1", "end 1"]);
    // The next drag starts afresh: a release at the end after a move short of it goes.
    void s.move(0.9);
    await s.release(1);
    expect(log.slice(4)).toEqual(["start 0.9", "end 0.9", "start 1 release", "end 1 release"]);
  });

  it("keeps going after a failed request", async () => {
    const sent: string[] = [];
    const s = new TbarSender(async (p, r) => {
      sent.push(`${p}${r ? " release" : ""}`);
      if (p === 0.3) throw new Error("refused");
    });
    void s.move(0.3);
    await s.release(0.6);
    expect(sent).toEqual(["0.3", "0.6 release"]);
  });

  it("arrow keys only move the bar; Enter, Home and End let go", () => {
    for (const k of ["ArrowRight", "ArrowLeft", "ArrowUp", "ArrowDown", "PageUp", "PageDown"]) expect(tbarKeyEnds(k)).toBe(false);
    for (const k of ["Enter", "Home", "End"]) expect(tbarKeyEnds(k)).toBe(true);
  });
});

describe("transitions", () => {
  it("groups wipes and keeps a wipe's direction", () => {
    expect(kindGroup("wipeCircle")).toBe("wipe");
    expect(kindGroup("mix")).toBe("mix");
    expect(kindFor("wipe", "mix")).toBe("wipeLeft");
    expect(kindFor("wipe", "wipeUp")).toBe("wipeUp");
    expect(kindFor("fade", "wipeUp")).toBe("fade");
  });

  it("durations", () => {
    expect(durationText(500)).toBe("0.5 s");
    expect(durationText(1000)).toBe("1 s");
    expect(durationText(1500)).toBe("1.5 s");
    expect(durationOptions(1000).map((o) => o.value)).toEqual(["500", "1000", "2000", "3000"]);
    expect(durationOptions(1500).map((o) => o.value)).toEqual(["500", "1000", "1500", "2000", "3000"]);
  });

  it("the Take button's detail", () => {
    expect(takeDetail({ kind: "mix", durationMs: 1000 })).toBe("Mix · 1 s");
    expect(takeDetail({ kind: "wipeRight", durationMs: 500 })).toBe("Wipe right · 0.5 s");
    expect(takeDetail({ kind: "cut", durationMs: 1000 })).toBe("Cut");
  });
});

const scene = (id: string, name: string, camera?: string): TranseptScene => ({ id, name, camera, layers: camera ? [{ source: { kind: "camera", camera } }] : [] });
const status = (s: Partial<CameraStatus>): CameraStatus => ({ state: "online", ...s });
const camera = (id: string, s: Partial<CameraStatus> = {}, control: TranseptCameraEntry["control"] = { kind: "network" }): TranseptCameraEntry => ({
  id,
  name: id,
  model: "generic",
  keepConnected: false,
  control,
  presets: [],
  status: status(s),
});

describe("scenes", () => {
  const scenes = [scene("a", "Wide", "c1"), scene("b", "Pulpit", "c2")];
  it("buses", () => {
    expect(sceneBus("a", { program: "a", preview: "b" })).toBe("program");
    expect(sceneBus("b", { program: "a", preview: "b" })).toBe("preview");
    expect(sceneBus("a", { program: "a", preview: "a" })).toBe("both");
    expect(sceneBus("a", undefined)).toBeNull();
  });
  it("tally: red on program, green on preview, from the engine's tally", () => {
    // A two-shot (c1 and c2 as layers) on program, input t on preview.
    const sw = { tally: { program: ["c1", "c2", "two"], preview: ["b", "t"] } };
    expect(tallyOf(["c1"], sw)).toBe("program");
    expect(tallyOf(["t"], sw)).toBe("preview");
    expect(tallyOf(["x", null, undefined], sw)).toBeNull();
    // Program wins over preview.
    expect(tallyOf(["c1"], { tally: { program: ["c1"], preview: ["c1"] } })).toBe("program");
    // A camera's own scene follows its camera: on air through the two-shot.
    expect(sceneTally(scenes[0]!, sw)).toBe("program");
    expect(sceneTally({ id: "b", camera: undefined }, { tally: { program: [], preview: ["b"] } })).toBe("preview");
    expect(sceneTally(scenes[0]!, undefined)).toBeNull();
  });
  it("names and cameras", () => {
    expect(sceneName(scenes, "b")).toBe("Pulpit");
    expect(sceneName(scenes, undefined)).toBe("None");
    expect(sceneName(scenes, "x")).toBe("Unknown scene");
    expect(sceneCamera(scenes[1], [camera("c1"), camera("c2")])?.id).toBe("c2");
    expect(sceneCamera({ id: "z", name: "Z", layers: [{ source: { kind: "camera", camera: "c1" } }] }, [camera("c1")])?.id).toBe("c1");
  });
});

describe("cameras", () => {
  it("status lines", () => {
    expect(cameraStatus(status({}))).toEqual({ status: "ok", text: "Online", detail: null });
    expect(cameraStatus(status({ lastPreset: 3 })).text).toBe("Online · at preset 3");
    expect(cameraStatus(status({ movingTo: 2 })).text).toBe("Moving to preset 2");
    const u = cameraStatus(status({ state: "unreachable", lastError: "no reply within 1000 ms" }));
    expect(u.status).toBe("error");
    expect(u.text).toBe("Unreachable");
    expect(u.detail).toBe("no reply within 1000 ms");
    expect(cameraStatus(status({ reply: "error", replyError: 65 })).detail).toContain("not executable now");
    expect(cameraStatus(status({ state: "off" })).status).toBe("off");
  });
  it("who can move", () => {
    expect(canMove(camera("a"))).toBe(true);
    expect(canMove(camera("a", { state: "unreachable" }))).toBe(true);
    expect(canMove(camera("a", {}, { kind: "none" }))).toBe(false);
    expect(canMove(camera("a", { state: "off" }))).toBe(false);
  });
  it("presets and speed", () => {
    expect(presetLabel({ number: 3, name: "" })).toBe("Preset 3");
    expect(presetLabel({ number: 3, name: "Pulpit" })).toBe("Pulpit");
    expect(speedValue(5)).toBe(0.5);
    expect(speedValue(0)).toBe(0.1);
    expect(speedValue(12)).toBe(1);
  });
  it("roles", () => {
    expect(canOperate("operator")).toBe(true);
    expect(canOperate("admin")).toBe(true);
    expect(canOperate("viewer")).toBe(false);
  });
});

describe("the luma wipe's pattern", () => {
  const inputs = [
    { id: "i1", source: { kind: "colour" as const, colour: "#000000" } },
    { id: "i2", source: { kind: "still" as const, media: "m" } },
  ];
  it("keeps the one set, else takes the first still, else the first input", () => {
    expect(lumaPattern("i1", inputs)).toBe("i1");
    expect(lumaPattern("gone", inputs)).toBe("i2");
    expect(lumaPattern(undefined, [inputs[0]!])).toBe("i1");
    expect(lumaPattern(undefined, [])).toBeNull();
  });
  it("names it on the Take button", () => {
    expect(takeDetail({ kind: "luma", durationMs: 1000, pattern: "i2" })).toBe("Luma · 1 s");
    expect(kindGroup("luma")).toBe("luma");
  });
});
