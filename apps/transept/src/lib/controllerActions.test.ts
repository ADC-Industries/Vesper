import { describe, expect, it } from "vitest";
import type { TranseptDestination, TranseptStatus, TranseptStreamsStatus } from "$protocol";
import {
  actionLabel,
  actionMissing,
  detailOf,
  flashes,
  keyFaces,
  keyState,
  needsHold,
  newAction,
  readConfig,
  requestFor,
  TALLY_PREVIEW,
  TALLY_PROGRAM,
  type Binding,
  type TranseptAction,
  type World,
} from "./controllerActions";
import { writeConfig } from "@vesper/client/controllers";

// Synthetic switcher: two cameras' scenes and a made scene, one camera with a named preset, one
// global layer (shown), one destination ticked for Go live.
function status(over: { program?: string; preview?: string; ftb?: boolean; inTransition?: boolean; captionsOn?: boolean; layerVisible?: boolean; tally?: { program: string[]; preview: string[] } } = {}): TranseptStatus {
  const program = over.program ?? "s-a";
  const preview = over.preview ?? "s-b";
  // The engine's tally: each bus's scene and the camera of a camera's scene.
  const cam: Record<string, string> = { "s-a": "cam-a", "s-b": "cam-b" };
  const tally = over.tally ?? { program: [program, cam[program]].filter((x): x is string => !!x), preview: [preview, cam[preview]].filter((x): x is string => !!x) };
  return {
    enabled: true,
    running: true,
    cameras: [
      { id: "cam-a", name: "Camera A", presets: [{ number: 2, name: "Pulpit" }] },
      { id: "cam-b", name: "Camera B", presets: [] },
    ],
    scenes: [
      { id: "s-a", name: "Camera A", camera: "cam-a", layers: [] },
      { id: "s-b", name: "Camera B", camera: "cam-b", layers: [] },
      { id: "s-wide", name: "Wide + Lower third", layers: [] },
    ],
    inputs: [],
    globalLayers: [{ id: 7, name: "Logo", source: { kind: "color" }, visible: over.layerVisible ?? true }],
    switcher: {
      program,
      preview,
      tally,
      transition: { kind: "mix", durationMs: 1000 },
      inTransition: over.inTransition ?? false,
      position: 0,
      ftb: over.ftb ?? false,
      ftbLevel: 0,
    },
    captions: { settings: { mode: "embedded" }, on: over.captionsOn ?? false, lines: [] },
  } as unknown as TranseptStatus;
}

const DEST: TranseptDestination[] = [
  { id: "d1", name: "Example stream", selected: true } as unknown as TranseptDestination,
  { id: "d2", name: "Backup", selected: false } as unknown as TranseptDestination,
];

function streamsStatus(live: boolean, recording: boolean): TranseptStreamsStatus {
  return {
    streams: live ? [{ destination: "d1", name: "Example stream", state: "live" }] : [],
    recording: recording ? { folder: "/rec", file: "test.mkv", state: "live" } : undefined,
    disk: {},
    alerts: [],
    busy: live || recording,
  } as unknown as TranseptStreamsStatus;
}

const world = (st = status(), live = false, recording = false): World => ({ status: st, streams: streamsStatus(live, recording), destinations: DEST });

describe("switcher actions", () => {
  it("preview input N puts the Nth scene on preview, and says when there is none", () => {
    expect(requestFor({ type: "previewInput", index: 2 }, world())).toEqual({ kind: "preview", scene: "s-wide" });
    expect(requestFor({ type: "previewInput", index: 5 }, world())).toEqual({ none: "There is no input 6" });
    expect(requestFor({ type: "scenePreview", scene: "s-b" }, world())).toEqual({ kind: "preview", scene: "s-b" });
    expect(requestFor({ type: "scenePreview", scene: "gone" }, world())).toEqual({ none: "That scene was removed" });
  });

  it("cut, auto and fade to black (on, then up from black)", () => {
    expect(requestFor({ type: "cut" }, world())).toEqual({ kind: "cut" });
    expect(requestFor({ type: "auto" }, world())).toEqual({ kind: "take" });
    expect(requestFor({ type: "ftb" }, world())).toEqual({ kind: "ftb", on: true });
    expect(requestFor({ type: "ftb" }, world(status({ ftb: true })))).toEqual({ kind: "ftb", on: false });
  });

  it("a camera preset: a named camera, or the camera of the scene on preview", () => {
    expect(requestFor({ type: "preset", camera: "cam-a", number: 2 }, world())).toEqual({ kind: "preset", camera: "cam-a", number: 2 });
    expect(requestFor({ type: "preset", camera: null, number: 3 }, world())).toEqual({ kind: "preset", camera: "cam-b", number: 3 });
    expect(requestFor({ type: "preset", camera: null, number: 3 }, world(status({ preview: "s-wide" })))).toEqual({ none: "The scene on preview shows no camera" });
    expect(requestFor({ type: "preset", camera: "gone", number: 1 }, world())).toEqual({ none: "That camera was removed" });
    expect(actionLabel({ type: "preset", camera: "cam-a", number: 2 }, world())).toBe("Pulpit");
    expect(actionLabel({ type: "preset", camera: "cam-a", number: 4 }, world())).toBe("Preset 4");
    expect(detailOf({ type: "preset", camera: null, number: 1 }, world())).toBe("Camera B");
  });

  it("go live starts the ticked destinations; toggle stops while live; stop does nothing when off air", () => {
    expect(requestFor({ type: "live", op: "toggle" }, world())).toEqual({ kind: "goLive", destinations: ["d1"] });
    expect(requestFor({ type: "live", op: "toggle" }, world(status(), true))).toEqual({ kind: "stopLive" });
    expect(requestFor({ type: "live", op: "stop" }, world())).toEqual({ none: null });
    expect(requestFor({ type: "live", op: "start" }, world(status(), true))).toEqual({ none: null });
    expect(requestFor({ type: "live", op: "start" }, { ...world(), destinations: [DEST[1]!] })).toEqual({ none: "No destination is ticked for Go live" });
    expect(actionLabel({ type: "live", op: "toggle" }, world())).toBe("Go Live");
    expect(actionLabel({ type: "live", op: "toggle" }, world(status(), true))).toBe("Stop Stream");
  });

  it("record, captions and a global layer: start/on, stop/off and toggles from the state now", () => {
    expect(requestFor({ type: "record", op: "toggle" }, world())).toEqual({ kind: "record", on: true });
    expect(requestFor({ type: "record", op: "toggle" }, world(status(), false, true))).toEqual({ kind: "record", on: false });
    expect(requestFor({ type: "record", op: "start" }, world(status(), false, true))).toEqual({ none: null });
    expect(actionLabel({ type: "record", op: "toggle" }, world(status(), false, true))).toBe("Stop Rec");
    expect(requestFor({ type: "captions", op: "toggle" }, world())).toEqual({ kind: "captions", on: true });
    expect(requestFor({ type: "captions", op: "off" }, world(status({ captionsOn: true })))).toEqual({ kind: "captions", on: false });
    expect(requestFor({ type: "captions", op: "on" }, world(status({ captionsOn: true })))).toEqual({ none: null });
    expect(requestFor({ type: "globalLayer", id: 7, op: "toggle" }, world())).toEqual({ kind: "globalLayer", id: 7, on: false });
    expect(requestFor({ type: "globalLayer", id: 7, op: "on" }, world(status({ layerVisible: false })))).toEqual({ kind: "globalLayer", id: 7, on: true });
    expect(requestFor({ type: "globalLayer", id: 9, op: "on" }, world())).toEqual({ none: "That global layer was removed" });
    expect(actionLabel({ type: "globalLayer", id: 7, op: "off" }, world())).toBe("Hide Logo");
    expect(actionMissing({ type: "globalLayer", id: 9, op: "on" }, world())).toBe(true);
  });

  it("fade to black, going live or stopping and stopping a recording need the hold; the rest go at once", () => {
    expect(needsHold({ type: "ftb" })).toBe(true);
    expect(needsHold({ type: "live", op: "start" })).toBe(true);
    expect(needsHold({ type: "live", op: "toggle" })).toBe(true);
    expect(needsHold({ type: "record", op: "stop" })).toBe(true);
    expect(needsHold({ type: "record", op: "toggle" })).toBe(true);
    expect(needsHold({ type: "record", op: "start" })).toBe(false);
    expect(needsHold({ type: "cut" })).toBe(false);
    expect(needsHold({ type: "auto" })).toBe(false);
    expect(detailOf({ type: "ftb" }, world())).toBe("Hold");
  });

  it("new actions start from the first scene and layer", () => {
    expect(newAction("scenePreview", world())).toEqual({ type: "scenePreview", scene: "s-a" });
    expect(newAction("globalLayer", world())).toEqual({ type: "globalLayer", id: 7, op: "toggle" });
    expect(newAction("cut", world())).toEqual({ type: "cut" });
  });
});

describe("key feedback", () => {
  it("tally: program red, preview green, else dark; the same scene on both is program", () => {
    expect(keyState({ type: "previewInput", index: 0 }, world())).toEqual({ highlight: "live", color: TALLY_PROGRAM });
    expect(keyState({ type: "scenePreview", scene: "s-b" }, world())).toEqual({ highlight: "active", color: TALLY_PREVIEW });
    expect(keyState({ type: "previewInput", index: 2 }, world())).toEqual({ highlight: "none", color: null });
    expect(keyState({ type: "previewInput", index: 0 }, world(status({ program: "s-a", preview: "s-a" }))).highlight).toBe("live");
  });

  it("a camera's key lights from the engine's tally: a made scene on program showing that camera", () => {
    const st = status({ program: "s-wide", preview: "s-b", tally: { program: ["s-wide", "cam-a"], preview: ["s-b", "cam-b"] } });
    expect(keyState({ type: "scenePreview", scene: "s-a" }, world(st))).toEqual({ highlight: "live", color: TALLY_PROGRAM });
    expect(keyState({ type: "previewInput", index: 2 }, world(st))).toEqual({ highlight: "live", color: TALLY_PROGRAM });
    expect(keyState({ type: "scenePreview", scene: "s-b" }, world(st))).toEqual({ highlight: "active", color: TALLY_PREVIEW });
  });

  it("live, recording, fade to black, captions, layers and a running take light their keys", () => {
    expect(keyState({ type: "live", op: "toggle" }, world()).highlight).toBe("none");
    expect(keyState({ type: "live", op: "toggle" }, world(status(), true)).highlight).toBe("live");
    expect(keyState({ type: "record", op: "toggle" }, world(status(), false, true)).highlight).toBe("live");
    expect(keyState({ type: "ftb" }, world(status({ ftb: true }))).highlight).toBe("live");
    expect(keyState({ type: "captions", op: "toggle" }, world(status({ captionsOn: true }))).highlight).toBe("active");
    expect(keyState({ type: "captions", op: "off" }, world(status({ captionsOn: true }))).highlight).toBe("none");
    expect(keyState({ type: "globalLayer", id: 7, op: "toggle" }, world()).highlight).toBe("active");
    expect(keyState({ type: "globalLayer", id: 7, op: "toggle" }, world(status({ layerVisible: false }))).highlight).toBe("none");
    expect(keyState({ type: "auto" }, world(status({ inTransition: true }))).highlight).toBe("active");
  });

  it("a deck page's faces: labels, tally, a page key, the press flash and a hold under way", () => {
    const page: Record<string, Binding> = {
      "0": { action: { type: "previewInput", index: 0 } },
      "1": { action: { type: "previewInput", index: 1 } },
      "2": { action: { type: "cut" }, color: "#3559c7" },
      "3": { action: { type: "ftb" } },
      "4": { action: { type: "page", op: "next" } },
      "5": { action: { type: "auto" }, label: "TAKE" },
    };
    const faces = keyFaces({ cols: 3, rows: 2 }, page, 0, 2, world(), new Set([2]), "blue", new Set([3]));
    expect(faces).toHaveLength(6);
    expect(faces[0]).toMatchObject({ label: "Camera A", detail: "Input 1", highlight: "live", color: TALLY_PROGRAM });
    expect(faces[1]).toMatchObject({ label: "Camera B", highlight: "active", color: TALLY_PREVIEW });
    expect(faces[2]).toMatchObject({ label: "Cut", color: "#3559c7", highlight: "flash", ring: "#3b8cff" });
    expect(faces[3]).toMatchObject({ label: "FTB", detail: "Hold", highlight: "flash", ring: "#f5a623" });
    expect(faces[4]).toMatchObject({ label: "Next Page", detail: "1 / 2" });
    expect(faces[5]).toMatchObject({ label: "TAKE", detail: "Mix · 1 s" });
    expect(flashes({ type: "cut" })).toBe(true);
    expect(flashes({ type: "live", op: "toggle" })).toBe(false);
  });
});

describe("mappings", () => {
  it("a saved configuration reads back; actions Transept doesn't know are left out", () => {
    const a: TranseptAction = { type: "preset", camera: "cam-a", number: 2 };
    const text = writeConfig({
      version: 1,
      decks: { "0080-T1": { model: "Stream Deck MK.2", pages: [{ "0": { action: a, label: "Pulpit" }, "1": { action: { type: "macro", id: "x" } as never } }] } },
      midi: [{ port: "Pads", kind: "note", channel: 1, number: 36, binding: { action: { type: "cut" } } }],
    });
    const c = readConfig(text)!;
    expect(c.decks["0080-T1"]!.pages[0]).toEqual({ "0": { action: a, label: "Pulpit" } });
    expect(c.midi).toHaveLength(1);
    expect(readConfig("not json")).toBeNull();
  });
});
