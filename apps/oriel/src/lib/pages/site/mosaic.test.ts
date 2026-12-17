import { describe, expect, it } from "vitest";
import type { MosaicBox, MosaicChannel, MosaicScreen, MosaicState, MosaicWall } from "$protocol";
import {
  stepInfo,
  sourceHost,
  withStepGroup,
  boxProduct,
  boxSiteText,
  dbLabel,
  hasSound,
  newSound,
  soundDeviceChoices,
  modeChoices,
  modeLabel,
  modeValue,
  parseMode,
  addressNote,
  boxLogoNote,
  logoNote,
  updatesNote,
  boxSummary,
  cellChoices,
  cellKey,
  displaySources,
  displayTiles,
  draftOf,
  editableSettings,
  emptyWall,
  feedChoices,
  feedLabel,
  feedSource,
  feedValue,
  freeScreens,
  parseFeed,
  parseKey,
  placeScreen,
  resizeWall,
  sameSettings,
  screenLabel,
  screenStatus,
  WAITING_TEXT,
  settingsToSave,
  wallBody,
  wallLayout,
  wallProblem,
  wallStatus,
  tileSyncs,
} from "./mosaic";

const settings = { fit: "fit", rotation: 0, overscan: 0, fallback: "logo", fallbackAfterSeconds: 5 } as const;
const screen = (number: number, extra: Partial<MosaicScreen> = {}): MosaicScreen => ({
  number,
  name: `HDMI-${number}`,
  feed: { kind: "none" },
  showing: "",
  settings: { ...settings },
  status: "idle",
  ...extra,
});
const box = (name: string, extra: Partial<MosaicBox> = {}): MosaicBox => ({
  machine: `fp-${name}`,
  name,
  health: "online",
  reachable: true,
  screens: [screen(1), screen(2)],
  ...extra,
});
const main: MosaicChannel = { id: "c1", name: "Main", source: "BOOTH (Program)", screens: 1 };

describe("Site ▸ Displays logic", () => {
  const state: MosaicState = { managed: true, boxes: [box("Lobby"), box("Chapel", { screens: [], reachable: false })], channels: [main] };

  it("lists every screen of the display boxes", () => {
    const t = displayTiles(state);
    expect(t.map((x) => x.key)).toEqual(["fp-Lobby/1", "fp-Lobby/2"]);
    expect(screenLabel(t[1]!)).toBe("Lobby · 2 HDMI-2");
    expect(displayTiles(null)).toEqual([]);
  });

  it("says what a feed is", () => {
    expect(feedLabel({ kind: "none" }, [main])).toBe("Nothing (desktop)");
    expect(feedLabel({ kind: "source", source: "BOOTH (Stage)" }, [main])).toBe("BOOTH (Stage)");
    expect(feedLabel({ kind: "channel", channel: "c1" }, [main])).toBe("Channel Main · BOOTH (Program)");
    expect(feedLabel({ kind: "channel", channel: "gone" }, [main])).toBe("A deleted channel");
  });

  it("round-trips the feed picker's values and offers channels before sources", () => {
    for (const f of [{ kind: "none" }, { kind: "source", source: "A (b)" }, { kind: "channel", channel: "c1" }] as const) {
      expect(parseFeed(feedValue(f))).toEqual(f);
    }
    const c = feedChoices(["X (1)"], [main], { kind: "source", source: "GONE (2)" });
    expect(c.map((o) => o.label)).toEqual(["Nothing (desktop)", "Channel: Main", "GONE (2)", "X (1)"]);
    expect(displaySources(["omt:GFX (Lower thirds)", "BOOTH (Program)"])).toEqual(["BOOTH (Program)"]);
  });

  it("puts a screen's state in words", () => {
    expect(screenStatus({ status: "showing" })).toEqual({ label: "Showing", status: "ok", title: undefined });
    expect(screenStatus({ status: "showing", testPattern: true }).label).toBe("Showing · test pattern");
    expect(screenStatus({ status: "offline", problem: "no answer" })).toEqual({ label: "Offline", status: "error", title: "no answer" });
    expect(screenStatus({ status: "unknown" })).toEqual({ label: "Unknown state", status: "off", title: undefined });
    // A change kept for a box that is away: waiting for the box, not an error.
    const w = screenStatus({ status: "offline", problem: "no answer", waiting: true });
    expect(w.label).toBe("Offline · change waiting");
    expect(w.status).toBe("warn");
    expect(w.title).toBe(`${WAITING_TEXT}\nno answer`);
  });

  it("sums a box up for Site ▸ Devices", () => {
    const b = box("Lobby", { screens: [screen(1, { feed: { kind: "channel", channel: "c1" } }), screen(2)] });
    expect(boxSummary(b, [main])).toBe("2 screens · Channel Main, idle");
    expect(boxSummary(box("X", { reachable: false, problem: "offline in the site" }), [])).toBe("Displays: offline in the site");
  });
});

import { ownDisplays } from "./mosaic";

describe("Site ▸ Displays: a screen's settings (H08-1)", () => {
  const tile = { rows: 1, columns: 2, row: 0, column: 1, bezelMm: [0, 0] as [number, number], group: "wall:Front" };
  it("never sends a wall's tile back, so a screen out of its wall isn't cropped again", () => {
    const inWall = { ...settings, tile };
    const draft = editableSettings(inWall);
    expect(draft).not.toHaveProperty("tile");
    // The wall went (the server's settings have no tile now); the operator changes Rotation.
    const body = settingsToSave(draft, { ...draft, rotation: 90 }, { ...settings });
    expect(body).toEqual({ ...settings, rotation: 90 });
    expect(body).not.toHaveProperty("tile");
    // Even a draft copied with its tile by an older build.
    expect(settingsToSave(inWall, { ...inWall, overscan: 2 }, { ...settings, tile })).not.toHaveProperty("tile");
  });
  it("sends only what the operator changed, over what the server has now", () => {
    const base = { ...settings };
    // Another admin set the fallback meanwhile; this one changes the fit.
    const body = settingsToSave(base, { ...base, fit: "fill" }, { ...settings, fallback: "black" });
    expect(body).toEqual({ ...settings, fit: "fill", fallback: "black" });
    // Rotation from the picker as text is sent as a number.
    expect(settingsToSave(base, { ...base, rotation: "180" as never }, base).rotation).toBe(180);
    // A sound taken off is taken off.
    const withSound = { ...settings, sound: { device: "hdmi", volumeDb: 0, mute: false } };
    expect(settingsToSave(withSound, { ...settings }, withSound)).not.toHaveProperty("sound");
  });
  it("tells settings apart, the tile aside", () => {
    expect(sameSettings({ ...settings, tile }, { ...settings })).toBe(true);
    expect(sameSettings({ ...settings }, { ...settings, overscan: 1 })).toBe(false);
  });
});

describe("this server's own displays", () => {
  it("names what drives each", () => {
    const d = ownDisplays(
      [
        { id: "HDMI-A-1", name: "Stage Monitor", connected: true, boundTo: ["o1"] },
        { id: "DP-1", name: "DP-1", connected: false, boundTo: [] },
      ],
      [{ id: "o1", name: "Stage out", screen: "s1" }],
      [{ id: "s1", name: "Stage" }],
    );
    expect(d[0]).toEqual({ id: "HDMI-A-1", name: "Stage Monitor (HDMI-A-1)", connected: true, drivenBy: ["Stage out → Stage"] });
    expect(d[1]!.name).toBe("DP-1");
  });
});

describe("Site ▸ Displays: the wall designer", () => {
  const wall: MosaicWall = {
    id: "w1",
    name: "Front",
    rows: 1,
    columns: 2,
    bezelMm: [10, 0],
    screenMm: [1000, 500],
    feed: { kind: "channel", channel: "c1" },
    cells: [{ row: 0, column: 0, machine: "fp-Lobby", screen: 1 }],
    status: "showing",
    synced: true,
    delayMs: 41.6,
    lateRecently: 0,
  };

  it("cuts the picture by the tiles, the bezels left out", () => {
    const l = wallLayout(wall);
    // 1000 + 10 + 1000 wide, 500 high.
    expect(l.aspect).toBeCloseTo(2010 / 500);
    expect(l.cells).toHaveLength(2);
    expect(l.cells[1]?.x).toBeCloseTo(1010 / 2010);
    expect(l.cells[1]?.w).toBeCloseTo(1000 / 2010);
    expect(l.cells[0]?.h).toBe(1);
    // No size given: 16:9 screens.
    expect(wallLayout({ rows: 2, columns: 2, bezelMm: [0, 0] }).aspect).toBeCloseTo(16 / 9);
  });

  it("places, moves and takes out screens", () => {
    const a = { machine: "fp-A", screen: 1 };
    let cells = placeScreen([], 0, 1, a);
    expect(cellKey(cells, 0, 1)).toBe("fp-A/1");
    cells = placeScreen(cells, 0, 0, a);
    expect(cells).toEqual([{ row: 0, column: 0, machine: "fp-A", screen: 1 }]);
    cells = placeScreen(cells, 0, 0, { machine: "fp-B", screen: 2 });
    expect(cells).toEqual([{ row: 0, column: 0, machine: "fp-B", screen: 2 }]);
    expect(placeScreen(cells, 0, 0, null)).toEqual([]);
    expect(parseKey("fp-a/b/3")).toEqual({ machine: "fp-a/b", screen: 3 });
    expect(parseKey("")).toBeNull();
  });

  it("drops cells outside a smaller wall, and checks a draft", () => {
    const d = { ...emptyWall("Side"), rows: 2, columns: 2, cells: [{ row: 1, column: 1, machine: "m", screen: 1 }] };
    expect(resizeWall(d, 1, 2).cells).toEqual([]);
    expect(resizeWall(d, 40, 0).rows).toBe(16);
    expect(wallProblem(d, [wall], null)).toBeNull();
    expect(wallProblem({ ...d, name: "front" }, [wall], null)).toMatch(/has that name/);
    expect(wallProblem({ ...d, name: "front" }, [wall], "w1")).toBeNull();
    expect(wallProblem({ ...d, bezelMm: [5, 0] }, [], null)).toMatch(/visible size/);
    expect(wallProblem({ ...d, bezelMm: [5, 0], screenMm: [1200, 680] }, [], null)).toBeNull();
    expect(wallProblem({ ...d, name: " " }, [], null)).toMatch(/name/);
    expect(draftOf(wall).cells).toEqual(wall.cells);
  });

  it("keeps a size typed away or emptied out of the cells' way (H08-3)", () => {
    const d = { ...emptyWall("Side"), rows: 2, columns: 4, cells: [{ row: 1, column: 3, machine: "m", screen: 1 }] };
    // An emptied field keeps the size, and the cells.
    expect(resizeWall(d, Number.NaN, d.columns)).toEqual(d);
    expect(resizeWall(d, d.rows, Number.NaN)).toEqual(d);
    // The whole value, once: 12 columns keep every cell.
    expect(resizeWall(d, 2, 12).cells).toEqual(d.cells);
  });

  it("keeps the wall's live feed unless the designer's Shows was changed (H08-2)", () => {
    const d = { ...draftOf(wall), name: " Front " };
    const now = { feed: { kind: "source", source: "CAM (1)" } as const };
    // The feed changed elsewhere while the designer was open; the bezels are saved.
    expect(wallBody(d, now, false).feed).toEqual(now.feed);
    expect(wallBody(d, now, false).name).toBe("Front");
    // The designer's own Shows was changed: that one.
    expect(wallBody({ ...d, feed: { kind: "none" } }, now, true).feed).toEqual({ kind: "none" });
    // A new wall: the draft's.
    expect(wallBody(d, undefined, false).feed).toEqual(wall.feed);
    // No visible size: left out.
    expect(wallBody({ ...d, screenMm: [0, 0] }, now, false)).not.toHaveProperty("screenMm");
  });

  it("keeps a cell's screen that no box lists now, so Save keeps it (R1-5)", () => {
    const st: MosaicState = { managed: true, channels: [main], boxes: [box("Lobby", { screens: [screen(2)] })] };
    const free = freeScreens(displayTiles(st), "w1");
    // fp-Gone's box was removed; fp-Lobby doesn't list screen 1 now.
    const cells = [
      { row: 0, column: 0, machine: "fp-Gone", screen: 3 },
      { row: 0, column: 1, machine: "fp-Lobby", screen: 1 },
    ];
    const a = cellChoices(cells, 0, 0, free);
    expect(a.map((o) => o.value)).toEqual(["", "fp-Gone/3", "fp-Lobby/2"]);
    expect(a[1]?.label).toBe("Screen 3 (not listed now)");
    expect(cellChoices(cells, 0, 1, free)[1]).toEqual({ value: "fp-Lobby/1", label: "Screen 1 (not listed now)" });
    // An empty cell offers only the listed screens; a listed screen in another cell moves here.
    expect(cellChoices(cells, 1, 0, free).map((o) => o.value)).toEqual(["", "fp-Lobby/2"]);
    const placed = [...cells, { row: 1, column: 1, machine: "fp-Lobby", screen: 2 }];
    expect(cellChoices(placed, 1, 0, free)[1]?.label).toBe("Lobby · 2 HDMI-2 (moves here)");
    expect(cellChoices(placed, 1, 1, free)[1]?.label).toBe("Lobby · 2 HDMI-2");
  });

  it("offers the screens not in another wall", () => {
    const st: MosaicState = { managed: true, channels: [main], boxes: [box("Lobby", { screens: [screen(1, { wall: "w1" }), screen(2), screen(3, { wall: "w2" })] })] };
    const tiles = displayTiles(st);
    expect(freeScreens(tiles, null).map((t) => t.screen.number)).toEqual([2]);
    expect(freeScreens(tiles, "w1").map((t) => t.screen.number)).toEqual([1, 2]);
  });

  it("says a wall's state and sync", () => {
    expect(wallStatus(wall)).toEqual({ label: "In step · 42 ms", status: "ok" });
    expect(wallStatus({ ...wall, synced: false, lateRecently: 4 }).status).toBe("warn");
    expect(wallStatus({ ...wall, status: "offline" }).label).toBe("Offline");
    expect(wallStatus({ ...wall, cells: [] }).label).toBe("No screens yet");
    expect(feedSource(wall.feed, [main])).toBe("BOOTH (Program)");
    expect(feedSource({ kind: "none" }, [main])).toBe("");
  });

  it("says each tile's frame sync (D5)", () => {
    const y = (extra = {}) => ({ group: "wall:Front", mode: "auto", delayMs: 51.6, late: 3, lateRecently: 0, ...extra });
    const st: MosaicState = {
      managed: true,
      channels: [],
      boxes: [
        box("Left", { screens: [screen(1, { status: "showing", sync: y() })] }),
        box("Right", { screens: [screen(1, { status: "showing", sync: y({ lateRecently: 2, late: 5 }) }), screen(2, { status: "lost" })] }),
        box("Side", { screens: [screen(1, { status: "showing" }), screen(2, { status: "showing", sync: y({ group: "wall:Side" }) })] }),
      ],
    };
    const cells = [
      { row: 0, column: 1, machine: "fp-Right", screen: 1 },
      { row: 0, column: 0, machine: "fp-Left", screen: 1 },
      { row: 1, column: 0, machine: "fp-Right", screen: 2 },
      { row: 1, column: 1, machine: "fp-Side", screen: 1 },
      { row: 1, column: 2, machine: "fp-Side", screen: 2 },
      { row: 0, column: 2, machine: "fp-Gone", screen: 4 },
    ];
    const rows = tileSyncs({ name: "Front", cells }, displayTiles(st));
    expect(rows.map((r) => r.cell)).toEqual(["R1 C1", "R1 C2", "R1 C3", "R2 C1", "R2 C2", "R2 C3"]);
    expect(rows[0]).toEqual({ cell: "R1 C1", screen: "Left · 1 HDMI-1", text: "auto · 52 ms · 3 late", ok: true });
    expect(rows[1]).toMatchObject({ text: "auto · 52 ms · 5 late (2 lately)", ok: false });
    expect(rows[2]).toMatchObject({ screen: "Screen 4 (not listed now)", text: "Not listed now", ok: false });
    expect(rows[3]).toMatchObject({ text: "Feed lost · last picture", ok: false });
    expect(rows[4]).toMatchObject({ text: "No frame sync", ok: false });
    expect(rows[5]).toMatchObject({ text: "auto · 52 ms · 3 late · in wall:Side", ok: false });
  });

  it("says where a box's address came from (M3-2)", () => {
    expect(addressNote(box("Lobby", { address: "192.0.2.40", addressFrom: "site" }))).toBe("Address where the site sees its IDN Node");
    expect(addressNote(box("Lobby", { address: "lobby.local", addressFrom: "admin" }))).toContain("overrides");
    expect(addressNote(box("Lobby", { reachable: false }))).toBe("Lobby isn't answering · address not known yet");
  });

  it("says who has the logo (M3-4)", () => {
    expect(updatesNote({ updateManagedBy: "vesper" })).toBe("Carried by Vesper");
    expect(updatesNote({ updateManagedBy: "vesper-mosaic-display" })).toBe("Carried by Vesper Mosaic Display");
    expect(updatesNote({ updateManagedBy: "example-player" })).toBe("Carried by example-player");
    expect(updatesNote({})).toBeNull();
    const st: MosaicState = { managed: true, channels: [], boxes: [box("A", { logoState: "onBox" }), box("B", { logoState: "failed" })], logo: { hash: "h", width: 800, height: 400 } };
    expect(logoNote(st)).toBe("800 × 400 · on 1 of 2 display boxes (1 failed)");
    expect(boxLogoNote({ logoState: "failed" })).toBe("Failed");
    // R9 X2-2: a box that can't keep a logo is a note, not a failure.
    expect(boxLogoNote({ logoState: "notKept" })).toBe("This box's version doesn't keep a logo yet");
    expect(logoNote({ ...st, boxes: [...st.boxes, box("D", { logoState: "notKept" })] })).toBe("800 × 400 · on 1 of 3 display boxes (1 failed, 1 can't keep one yet)");
    expect(logoNote({ ...st, logo: undefined })).toContain("No logo");
  });
});

import { idnNodeNote } from "./mosaic";

describe("idnNodeNote", () => {
  it("says where this server's IDN Node runs", () => {
    expect(idnNodeNote(undefined)).toBeNull();
    expect(idnNodeNote({ mode: "hosted", siteState: "enrolled", clockLocked: true })).toEqual({
      text: "This server's IDN Node runs inside Vesper · site: enrolled · site clock locked",
      problem: false,
    });
    expect(idnNodeNote({ mode: "hosted", siteState: "none" })?.text).toBe("This server's IDN Node runs inside Vesper · site: not joined");
    expect(idnNodeNote({ mode: "hosted", siteState: "code_needed", clockLocked: false })?.text).toContain("site: code needed · site clock not locked");
    expect(idnNodeNote({ mode: "client" })).toEqual({ text: "This server uses the IDN Node already running on this machine", problem: false });
  });

  it("gives the reason when there is none", () => {
    const n = idnNodeNote({ mode: "unavailable", reason: "hosting the IDN Node is off on this machine (client only) and no IDN Node runs here", clientOnly: true });
    expect(n?.problem).toBe(true);
    expect(n?.text).toBe(
      "This server has no IDN Node (hosting the IDN Node is off on this machine (client only) and no IDN Node runs here): each screen gets the channel's source itself",
    );
    expect(idnNodeNote({ mode: "unavailable" })?.text).toBe("This server has no IDN Node: each screen gets the channel's source itself");
  });

  it("shows why the server stopped opening the approval window for it (R10 X1-3)", () => {
    const n = idnNodeNote({ mode: "hosted", siteState: "none", admissionProblem: "it didn't ask to join this site in 3 approval windows" });
    expect(n).toEqual({ text: "This server's IDN Node runs inside Vesper · site: not joined · it didn't ask to join this site in 3 approval windows", problem: true });
    expect(idnNodeNote({ mode: "client", admissionProblem: "why" })).toEqual({ text: "This server uses the IDN Node already running on this machine · why", problem: true });
  });
});

describe("Vesper Mosaic Display boxes (D3)", () => {
  const hd = { width: 1920, height: 1080, refreshMhz: 60000 };
  const pal = { width: 1920, height: 1080, refreshMhz: 50000 };
  const ntsc = { width: 1920, height: 1080, refreshMhz: 59940 };

  it("says what the box's IDN Node did with its sites (B27)", () => {
    expect(boxSiteText(box("Foyer"))).toBeNull();
    const back = { kind: "switched" as const, site: "Example Church", from: "Example Chapel", auto: true, text: "", at: 1 };
    expect(boxSiteText(box("Foyer", { siteNotice: back, otherSites: ["Example Chapel"] }))).toBe(
      "Switched to Example Church (auto): Example Chapel was out of reach. Also remembers Example Chapel.",
    );
    expect(boxSiteText(box("Foyer", { siteNotice: { ...back, auto: false } }))).toBe("Switched to Example Church.");
    expect(boxSiteText(box("Foyer", { siteNotice: { kind: "revoked", site: "Old Hall", text: "", at: 1 } }))).toBe("Old Hall revoked this box.");
    expect(boxSiteText(box("Foyer", { siteNotice: { kind: "tooMany", max: 8, text: "", at: 1 } }))).toBe(
      "It remembers too many sites (at most 8): forget one on the box.",
    );
    // A newer box's notice: its own words.
    expect(boxSiteText(box("Foyer", { siteNotice: { kind: "unknown", text: "Merged two sites.", at: 1 } }))).toBe("Merged two sites.");
    expect(boxSiteText(box("Foyer", { otherSites: ["A", "B"] }))).toBe("Also remembers A, B.");
  });

  it("names the program a box runs", () => {
    expect(boxProduct(box("Foyer", { version: "0.1.0" }))).toBe("Vesper Mosaic Display 0.1.0");
    expect(boxProduct(box("Foyer"))).toBe("Vesper Mosaic Display");
  });

  it("says where a Launcher-found box's address came from", () => {
    expect(addressNote(box("Foyer", { addressFrom: "launcher", address: "192.0.2.65" }))).toBe("Address where its Vesper Launcher reports from");
  });

  it("offers a screen's modes, preferred first, and reads them back", () => {
    expect(modeLabel(hd)).toBe("1920×1080 · 60 Hz");
    expect(modeLabel(ntsc)).toBe("1920×1080 · 59.94 Hz");
    const c = modeChoices(screen(1, { modes: [hd, pal] }));
    expect(c.map((o) => o.label)).toEqual(["The display's preferred mode", "1920×1080 · 60 Hz", "1920×1080 · 50 Hz"]);
    // The mode set stays offered when the display no longer lists it.
    expect(modeChoices(screen(1, { modes: [hd], mode: ntsc })).map((o) => o.value)).toEqual(["", modeValue(hd), modeValue(ntsc)]);
    for (const m of [hd, pal, ntsc]) expect(parseMode(modeValue(m))).toEqual(m);
    expect(modeValue(null)).toBe("");
    expect(parseMode("")).toBeNull();
    expect(parseMode("junk")).toBeNull();
  });
});

describe("a screen's sound (S1)", () => {
  it("is offered only on a box that says audio", () => {
    expect(hasSound(box("A", { capabilities: ["audio", "media"] }))).toBe(true);
    expect(hasSound(box("B", { capabilities: ["media"] }))).toBe(false);
    expect(hasSound(box("C"))).toBe(false);
  });

  it("starts on the box's default at 0 dB, unmuted", () => {
    expect(newSound()).toEqual({ device: "default", volumeDb: 0, mute: false });
  });

  it("says a volume in dB with its sign", () => {
    expect(dbLabel(0)).toBe("0 dB");
    expect(dbLabel(-0.01)).toBe("0 dB");
    expect(dbLabel(-6.5)).toBe("−6.5 dB");
    expect(dbLabel(3)).toBe("+3 dB");
  });

  it("lists the box's default, its cards, and a card set before that isn't listed now", () => {
    const cards = [
      { id: "hw:CARD=HDMI,DEV=3", name: "Example HDMI (device 3)", channels: 8, default: true },
      { id: "hw:CARD=HDMI,DEV=7", name: "Example HDMI (device 7)" },
    ];
    expect(soundDeviceChoices(cards, "hw:CARD=HDMI,DEV=7")).toEqual([
      { value: "default", label: "The box's default (Example HDMI (device 3))" },
      { value: "hw:CARD=HDMI,DEV=3", label: "Example HDMI (device 3) · 8 ch" },
      { value: "hw:CARD=HDMI,DEV=7", label: "Example HDMI (device 7)" },
    ]);
    expect(soundDeviceChoices([], "hw:CARD=Gone,DEV=0")).toEqual([
      { value: "default", label: "The box's default" },
      { value: "hw:CARD=Gone,DEV=0", label: "hw:CARD=Gone,DEV=0 (not listed now)" },
    ]);
    expect(soundDeviceChoices(null, "default")).toEqual([{ value: "default", label: "The box's default" }]);
  });
});

import { slideshowNote } from "./mosaic";

describe("slideshowNote (D9)", () => {
  const base = { on: true, mark: true, channel: "Lobby", supported: true, images: 4, bytes: 3565158, pushedAt: 1795000000 };
  it("says what is on the box and when it plays", () => {
    expect(slideshowNote(base)).toEqual({ status: "ok", label: "Lobby: 4 stills, 3.4 MB on the box" });
    expect(slideshowNote({ ...base, images: 1, bytes: 2048, playing: true })).toEqual({
      status: "warn",
      label: "Lobby: 1 still, 2 KB on the box · playing now (the feed is lost)",
    });
    expect(slideshowNote({ ...base, images: 0, bytes: 0, pushedAt: undefined }).label).toBe("Lobby: being put on the box");
  });
  it("says why there is none", () => {
    expect(slideshowNote({ ...base, supported: false })).toEqual({ status: "off", label: "This box's version doesn't keep a slideshow yet" });
    expect(slideshowNote({ ...base, on: false })).toEqual({ status: "off", label: "Off" });
    expect(slideshowNote({ ...base, channel: undefined }).label).toContain("no signage channel");
    expect(slideshowNote({ ...base, problem: "not put on the box: refused" })).toEqual({ status: "error", label: "not put on the box: refused" });
  });
});

import { offlineMarkNote } from "./mosaic";

describe("offlineMarkNote (O1)", () => {
  it("says what the box shows over the stills", () => {
    expect(offlineMarkNote({ on: true, mark: true, supported: true })).toBe("“Offline · showing saved slides” in the corner while the stills play");
    expect(offlineMarkNote({ on: true, mark: false, supported: true })).toBe("The stills play without a mark");
  });
  it("goes with the slideshow", () => {
    expect(offlineMarkNote({ on: false, mark: true, supported: true })).toBe("With the slideshow");
    expect(offlineMarkNote({ on: true, mark: true, supported: false })).toBe("With the slideshow");
  });
});

describe("screens kept in step", () => {
  const tile = (machine: string, n: number, x: Partial<MosaicScreen> & { group?: string; source?: string }, caps = ["walls", "sync"]) => {
    const { group, source, ...rest } = x;
    const screen = { number: n, name: `Screen ${n}`, status: "showing", feed: source ? { kind: "source", source } : { kind: "none" }, settings: group ? { stepGroup: group } : {}, ...rest } as unknown as MosaicScreen;
    return { box: { machine, name: machine, capabilities: caps } as unknown as MosaicBox, screen, key: `${machine}/${n}` };
  };

  it("keeps the group as people type it, none when blank", () => {
    expect(withStepGroup({ stepGroup: "Front" } as never, "  ")).toEqual({});
    expect(withStepGroup({} as never, " Front ")).toEqual({ stepGroup: "Front" });
    expect(sourceHost("BOOTH (Front)")).toBe("BOOTH");
    expect(sourceHost("BOOTH (Stage (left))")).toBe("BOOTH (Stage");
  });

  it("says how a screen in a group is doing, and what's wrong", () => {
    const a = tile("lobby", 1, { group: "Front", source: "BOOTH (Front)", sync: { group: "step:Front", mode: "auto", delayMs: 80.4, late: 3, lateRecently: 0 } });
    const b = tile("hall", 1, { group: "Front", source: "BOOTH (Key)" });
    const lone = tile("hall", 2, { source: "BOOTH (Front)" });
    expect(stepInfo(lone, [a, b, lone], [])).toBeNull();
    expect(stepInfo(a, [a, b, lone], [])).toMatchObject({ group: "Front", status: "ok", text: "In step · shared delay 80 ms" });
    expect(stepInfo(a, [a, b, lone], [])?.others).toHaveLength(1);
    const far = tile("hall", 1, { group: "Front", source: "STAGE (Key)" });
    expect(stepInfo(a, [a, far], [])?.text).toContain("BOOTH, STAGE");
    expect(stepInfo(tile("old", 1, { group: "Front" }, []), [], [])?.text).toContain("update it");
    expect(stepInfo(b, [a, b], [])?.text).toBe("No frame sync reported yet.");
    const late = tile("lobby", 1, { group: "Front", sync: { group: "step:Front", mode: "auto", delayMs: 80, late: 3, lateRecently: 2 } });
    expect(stepInfo(late, [late], [])).toMatchObject({ status: "warn", text: "In step · shared delay 80 ms · 2 pictures late lately" });
    const wall = tile("lobby", 1, { group: "Front", wall: "w1" });
    expect(stepInfo(wall, [wall], [])).toBeNull();
  });
});
