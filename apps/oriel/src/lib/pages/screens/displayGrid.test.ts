import { describe, expect, it } from "vitest";
import type { DisplayInfo, OutputState, ScreenState } from "$protocol";
import { gridSummary, gridTiles, notReachedLine, ownPlace, ownScreens, ownShows, ownStatus, ownTiles } from "./displayGrid";
import type { DisplayTile } from "./mosaic";

const mode = { width: 1920, height: 1080, refreshMhz: 60000 };
const display = (o: Partial<DisplayInfo>) => ({ id: "HDMI-A-1", name: "Projector", connected: true, boundTo: [], modes: [mode], preferred: mode, ...o }) as unknown as DisplayInfo;
const out = (o: Partial<OutputState>) => ({ binding: "o1", status: "ok", width: 1920, height: 1080, ...o }) as unknown as OutputState;
const running = (id: string, outputs: OutputState[], o: Partial<ScreenState> = {}) => ({ id, enabled: true, testPattern: null, outputs, ...o }) as unknown as ScreenState;
const outputs = [
  { id: "o1", name: "Main projector", screen: "s1" },
  { id: "o2", name: "Left", screen: "s1", tile: 0 },
];
const screens = [{ id: "s1", name: "Audience" }];
const one = (d: Partial<DisplayInfo>, live: ScreenState[]) => ownTiles([display(d)], outputs, screens, live)[0]!;

describe("this server's displays", () => {
  it("lists what is plugged in, and an empty connector only when an output is meant for it", () => {
    const tiles = ownTiles(
      [display({ id: "HDMI-A-1", boundTo: ["o1"] }), display({ id: "DP-1", connected: false, boundTo: ["o2"] }), display({ id: "DP-2", connected: false }), display({ id: "DP-3" })],
      outputs, screens, [],
    );
    expect(tiles.map((t) => t.key)).toEqual(["own/HDMI-A-1", "own/DP-1", "own/DP-3"]);
  });

  it("names the screen and the part of it a display shows", () => {
    expect(ownShows(one({ boundTo: ["o1"] }, []))).toBe("Audience");
    expect(ownShows(one({ boundTo: ["o2"] }, []))).toBe("Audience · part 1");
    expect(ownShows(one({}, []))).toBe("No screen uses it");
  });

  it("says where it is plugged in, at the size it runs at", () => {
    expect(ownPlace(one({}, []))).toBe("This server · HDMI-A-1 · 1920×1080");
    expect(ownPlace(one({ boundTo: ["o1"] }, [running("s1", [out({ width: 1280, height: 720 })])]))).toBe("This server · HDMI-A-1 · 1280×720");
    expect(ownPlace(one({ connected: false, boundTo: ["o1"] }, []))).toBe("This server · HDMI-A-1");
  });

  it("says how it is doing", () => {
    const b = { boundTo: ["o1"] };
    expect(ownStatus(one({ connected: false, boundTo: ["o1"] }, []))).toMatchObject({ label: "Nothing plugged in", status: "warn" });
    expect(ownStatus(one({}, []))).toMatchObject({ label: "Not used", status: "off" });
    expect(ownStatus(one(b, []))).toMatchObject({ label: "Switched off", status: "off" });
    expect(ownStatus(one(b, [running("s1", [out({})])]))).toMatchObject({ label: "Showing", status: "ok" });
    expect(ownStatus(one(b, [running("s1", [out({})], { enabled: false })]))).toMatchObject({ status: "off" });
    expect(ownStatus(one(b, [running("s1", [out({})], { testPattern: { type: "colorBars" } } as Partial<ScreenState>)]))).toMatchObject({ label: "Showing · test pattern" });
    expect(ownStatus(one(b, [running("s1", [out({ status: "error", detail: "the mode was refused" } as Partial<OutputState>)])]))).toEqual({ label: "Error", status: "error", title: "the mode was refused" });
  });

  it("sends a test pattern to each running screen once", () => {
    const live = [running("s1", [out({ binding: "o1" }), out({ binding: "o2" })])];
    const tiles = ownTiles([display({ id: "A", boundTo: ["o1"] }), display({ id: "B", boundTo: ["o2"] }), display({ id: "C" })], outputs, screens, live);
    expect(ownScreens(tiles)).toEqual(["s1"]);
    expect(ownScreens(ownTiles([display({ connected: false, boundTo: ["o1"] })], outputs, screens, live))).toEqual([]);
  });
});

describe("the one grid", () => {
  it("has this server's displays first, then the boxes' screens", () => {
    const box = { key: "m1/1", box: { machine: "m1" }, screen: { number: 1 } } as unknown as DisplayTile;
    expect(gridTiles([one({}, [])], [box]).map((t) => [t.kind, t.key])).toEqual([["own", "own/HDMI-A-1"], ["box", "m1/1"]]);
  });

  it("counts them in words", () => {
    expect(gridSummary(1, 0, 0)).toBe("1 display on this server");
    expect(gridSummary(2, 6, 4)).toBe("2 displays on this server · 6 screens on 4 display boxes");
    expect(gridSummary(0, 1, 1)).toBe("0 displays on this server · 1 screen on 1 display box");
  });

  it("has one line for boxes never reached", () => {
    expect(notReachedLine(0)).toBeNull();
    expect(notReachedLine(1)).toBe("1 display box hasn't been reached yet. Set its address in Vesper Site Manager.");
    expect(notReachedLine(3)).toBe("3 display boxes haven't been reached yet. Set their address in Vesper Site Manager.");
  });
});
