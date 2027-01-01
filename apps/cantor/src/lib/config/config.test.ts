import { describe, expect, it } from "vitest";
import type { CantorSurfaces } from "$protocol";
import {
  addSourceCmd,
  agoNow,
  agoText,
  allowAddressPut,
  messagesText,
  oscCountKey,
  oscMarks,
  senderText,
  auxNames,
  blockText,
  oscPortProblem,
  readAllowList,
  sameFields,
  surfaceFields,
  fedInputs,
  identifyReceiverCmd,
  layersCmd,
  layersProblem,
  nameCmd,
  nameRows,
  newLayerName,
  netWaitCmd,
  outputLimiterCmd,
  readClock,
  readNetWait,
  shortWaits,
  soundPlaces,
  shortWaitText,
  recallDefaultsCmd,
  scopeText,
  removeSourceCmd,
  sourceRouted,
  stripKeyOf,
  freeInputs,
  playedInputs,
  talkbackChannel,
  toggleStrip,
  toggleWedge,
} from "./config";

// The engine's state shape (synthetic).
function desk() {
  return {
    name: "Cantor",
    settings: {
      channels: Array.from({ length: 6 }, (_, i) => ({ name: i === 0 ? "Kick" : "", color: i === 0 ? "#3b5ba0" : "", source: i === 5 ? 63 : null })),
      aux: [{ name: "Wedge DS" }, { name: "" }],
      groups: [{ name: "Drums" }],
      matrix: [],
      fx: [{ name: "Vocal reverb" }],
      dca: [{ name: "Band", color: "#2f7d6b" }],
      mute_groups: [{ name: "All" }],
      main: { name: "Main", color: "" },
      stream: { name: "" },
      talkback: { channel: 5 },
    },
    clock: { source: "site", in_use: "site", held_s: null },
    input_sources: [
      { input: 1, kind: "idn", via: "STAGE (Stage box)", via_channel: 1, origin: { device: "Stage box A", channel: "Mic 1" } },
      { input: 2, kind: "idn", via: "STAGE (Stage box)", via_channel: 2, origin: { device: "Stage box A", channel: "Mic 2" } },
      { input: 7, kind: "card", via: "USB interface", via_channel: 1 },
      { input: 8, kind: null },
      { input: 20, kind: "idn", via: "BOOTH (Voice 1)", via_channel: 1, talkers: [] },
    ],
  };
}

describe("names and colours", () => {
  it("lists each family with its defaults", () => {
    expect(nameRows(desk(), "channels").slice(0, 2)).toEqual([
      { key: "ch:1", label: "Ch 1", name: "Kick", color: "#3b5ba0" },
      { key: "ch:2", label: "Ch 2", name: "", color: "" },
    ]);
    expect(nameRows(desk(), "dca")).toEqual([{ key: "dca:1", label: "DCA 1", name: "Band", color: "#2f7d6b" }]);
    expect(nameRows(desk(), "masters").map((r) => r.key)).toEqual(["main", "stream"]);
    expect(nameRows(null, "aux")).toEqual([]);
  });

  it("makes the engine's command for each", () => {
    expect(nameCmd("ch:3", { name: "  Lead  " })).toEqual({ cmd: "channel", body: { n: 3, name: "Lead" } });
    expect(nameCmd("aux:2", { color: "#b8456b" })).toEqual({ cmd: "bus", body: { bus: 2, color: "#b8456b" } });
    expect(nameCmd("main", { name: "PA" })).toEqual({ cmd: "bus", body: { bus: "main", name: "PA" } });
    expect(nameCmd("group:1", { name: "Drums" })).toEqual({ cmd: "group", body: { group: 1, name: "Drums" } });
    expect(nameCmd("matrix:2", { name: "Lobby" })).toEqual({ cmd: "matrix", body: { matrix: 2, name: "Lobby" } });
    expect(nameCmd("fx:1", { name: "Hall" })).toEqual({ cmd: "fx", body: { fx: 1, name: "Hall" } });
    expect(nameCmd("dca:4", { name: "Speech" })).toEqual({ cmd: "dca", body: { dca: 4, name: "Speech" } });
    expect(nameCmd("mute:2", { name: "Band", color: "" })).toEqual({ cmd: "mute_group", body: { group: 2, name: "Band", color: "" } });
    expect((nameCmd("ch:1", { name: "x".repeat(40) }).body as { name: string }).name).toHaveLength(32);
  });
});

describe("custom layers", () => {
  it("adds and takes off strips in order, and checks the list", () => {
    let l = { name: "Band", strips: [] as (number | string)[] };
    l = toggleStrip(l, "ch:8");
    l = toggleStrip(l, "dca:2");
    l = toggleStrip(l, "ch:3");
    expect(l.strips).toEqual([8, "dca:2", 3]);
    expect(toggleStrip(l, "ch:8").strips).toEqual(["dca:2", 3]);
    expect(stripKeyOf(4)).toBe("ch:4");
    expect(layersProblem([l])).toBeNull();
    expect(layersProblem([{ name: " ", strips: [1] }])).toMatch(/name/);
    expect(layersProblem([{ name: "A", strips: [] }])).toMatch(/no strips/);
    expect(layersProblem([l, { name: "band", strips: [1] }])).toMatch(/Two layers/);
    expect(layersProblem(Array.from({ length: 17 }, (_, i) => ({ name: `L${i}`, strips: [1] })))).toMatch(/16/);
    expect(layersCmd([{ name: " Band ", strips: [8, "dca:2"] }])).toEqual({ cmd: "layers", body: { layers: [{ name: "Band", strips: [8, "dca:2"] }] } });
    expect(newLayerName([{ name: "Layer 2", strips: [1] }])).toBe("Layer 3");
    expect(newLayerName([])).toBe("Layer 1");
  });
});

describe("inputs and sources", () => {
  it("lists the inputs in use and identifies", () => {
    expect(fedInputs(desk())).toEqual([
      { input: 1, label: "Stage box A · Mic 1", idn: true },
      { input: 2, label: "Stage box A · Mic 2", idn: true },
      { input: 7, label: "USB interface · 1", idn: false },
      { input: 20, label: "BOOTH (Voice 1) · 1", idn: true },
    ]);
    expect(identifyReceiverCmd("e1")).toEqual({ cmd: "identify_receiver", body: { output: "e1" } });
    expect(identifyReceiverCmd("e1", "Amp rack")).toEqual({ cmd: "identify_receiver", body: { output: "e1", receiver: "Amp rack" } });
  });

  // The desk's receiver as `GET /cantor/sources` gives it (from the engine's routing data: its
  // `desk.receiver`, the receiver's channels and its routes, desk inputs from 1).
  const rx = () => ({
    receiver: "Desk A",
    inputs: 16,
    routes: [
      { input: 1, source: "STAGE (Stage box)", sourceChannel: 0 },
      { input: 2, source: "STAGE (Stage box)", sourceChannel: 1 },
      { input: 7, source: "LOFT (Choir mics)", sourceChannel: 0 },
    ],
  });

  it("finds the free desk inputs: below the receiver's channels, no route, not Vesper's", () => {
    expect(freeInputs(rx())).toEqual([3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
    expect(freeInputs({ ...rx(), inputs: 64 })).not.toContain(62);
    expect(freeInputs({ ...rx(), inputs: 64 })).toContain(61);
    expect(freeInputs({ receiver: "", inputs: 0, routes: [] })).toEqual([]);
  });

  it("routes a source onto the desk's own receiver, channels from 0", () => {
    // Channels play inputs 1–5 (and 63): a run nobody plays comes first.
    const played = playedInputs(desk());
    expect([...played].sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 63]);
    const r = addSourceCmd(rx(), { name: "BOOTH (Playback)", channels: 2 }, played);
    expect(r).toEqual({
      cmd: {
        cmd: "route",
        body: {
          // The receiver as the routing data names it, never assumed from the desk's name.
          receiver: "Desk A",
          changes: [
            { ch: 7, tx: "BOOTH (Playback)", tx_ch: 0 },
            { ch: 8, tx: "BOOTH (Playback)", tx_ch: 1 },
          ],
        },
      },
      first: 8,
    });
    // Without a played-free run, any free run (here 3–6).
    const all = new Set(Array.from({ length: 16 }, (_, i) => i + 1));
    expect(addSourceCmd(rx(), { name: "X (Four)", channels: 4 }, all)).toMatchObject({ first: 3 });
    expect(addSourceCmd(rx(), { name: "BIG (Many)", channels: 14 })).toEqual({ error: expect.stringContaining("No 14 free") });
    expect(addSourceCmd({ receiver: "", inputs: 0, routes: [] }, { name: "X (One)", channels: 1 })).toEqual({ error: expect.stringContaining("receiver") });
  });

  it("knows which sources are on the desk and takes one off (no `tx`: cleared)", () => {
    expect(sourceRouted(rx(), { name: "STAGE (Stage box)" })).toBe(true);
    expect(sourceRouted(rx(), { name: "BOOTH (Playback)" })).toBe(false);
    expect(removeSourceCmd(rx(), { name: "STAGE (Stage box)" })).toEqual({
      cmd: "route",
      body: { receiver: "Desk A", changes: [{ ch: 0 }, { ch: 1 }] },
    });
    expect(removeSourceCmd(rx(), { name: "BOOTH (Playback)" })).toBeNull();
  });
});

describe("monitoring, snapshots and the engine", () => {
  it("reads the talkback channel and the wedges", () => {
    expect(talkbackChannel(desk())).toBe(5);
    expect(auxNames(desk())).toEqual(["Wedge DS", "Aux 2"]);
    expect(toggleWedge([3, 1], 2, true)).toEqual([1, 2, 3]);
    expect(toggleWedge([1, 2], 2, false)).toEqual([1]);
  });

  it("says the recall scope and makes its command", () => {
    expect(scopeText({ channels: true, buses: true, outputs: true })).toBe("Everything");
    expect(scopeText({ channels: true, buses: false, outputs: true })).toBe("Channels and outputs");
    expect(scopeText({ channels: false, buses: true, outputs: false })).toBe("Buses");
    expect(scopeText({ channels: false, buses: false, outputs: false })).toMatch(/Nothing/);
    expect(recallDefaultsCmd({ channels: true, buses: false, outputs: false })).toEqual({ cmd: "recall_defaults", body: { scope: { channels: true, buses: false, outputs: false } } });
    expect(recallDefaultsCmd(undefined, 1.26)).toEqual({ cmd: "recall_defaults", body: { fade_s: 1.3 } });
    expect(recallDefaultsCmd(undefined, 30)).toEqual({ cmd: "recall_defaults", body: { fade_s: 10 } });
    expect(recallDefaultsCmd(undefined, null)).toEqual({ cmd: "recall_defaults", body: { fade_s: null } });
  });

  it("says which clock the desk goes by", () => {
    expect(readClock(desk()).text).toBe("The site's clock");
    expect(readClock({ clock: { source: "site", in_use: "held", held_s: 7.4 } }).text).toBe("The site's clock, held for 7 s");
    expect(readClock({ clock: { source: "card", in_use: "own" } }).text).toBe("The input sound card");
    expect(readClock({ clock: { source: "own", in_use: "none" } }).text).toBe("This server's own clock");
    expect(readClock({}).text).toBe("—");
  });

  it("says a block size with its length", () => {
    expect(blockText(64)).toBe("64 samples · 1.33 ms");
  });
});

describe("control surfaces", () => {
  it("reads the OSC allow list and checks the port", () => {
    expect(readAllowList("")).toEqual({ allow: [], problem: "List at least one address: OSC has no password" });
    expect(readAllowList(" , ").problem).toMatch(/at least one address/);
    expect(readAllowList(" 192.168.1.40, 192.168.1.41\n192.168.1.40 fe80::1 ")).toEqual({ allow: ["192.168.1.40", "192.168.1.41", "fe80::1"], problem: null });
    expect(readAllowList("192.168.1.40, tablet.local").problem).toMatch(/tablet\.local.*isn't an IP address/);
    expect(readAllowList("192.168.1.300").problem).toMatch(/isn't an IP address/);
    expect(readAllowList(Array.from({ length: 33 }, (_, i) => `10.0.0.${i + 1}`).join(",")).problem).toBe("At most 32 addresses");
    expect(oscPortProblem(9000)).toBeNull();
    expect(oscPortProblem(80)).toMatch(/1024 to 65535/);
    expect(oscPortProblem(70000)).toMatch(/1024 to 65535/);
    expect(oscPortProblem(9000.5)).toMatch(/1024 to 65535/);
  });
});

describe("who is on the OSC port", () => {
  const surfaces = (allow: string[], over: Partial<CantorSurfaces["osc"]> = {}): CantorSurfaces => ({
    rev: 7,
    mackie: { port: "X-Touch", connected: true },
    osc: { on: true, port: 9000, allow, listening: 9000, clients: [], refused: [], ...over },
    midiInputs: [],
    midiOutputs: [],
    running: true,
  });

  it("says how long ago, counting on from the read", () => {
    expect(agoText(0.4)).toBe("just now");
    expect(agoText(12.7)).toBe("12 s ago");
    expect(agoText(59.9)).toBe("59 s ago");
    expect(agoText(185)).toBe("3 min ago");
    expect(agoText(7300)).toBe("2 h ago");
    expect(agoText(-3)).toBe("just now");
    expect(agoNow(2, 1000, 11_000)).toBe(12);
    expect(agoNow(2, 1000, 500)).toBe(2);
  });

  it("names a sender and its marks", () => {
    expect(senderText("192.168.1.40", 9001)).toBe("192.168.1.40:9001");
    expect(senderText("fe80::1", 9001)).toBe("[fe80::1]:9001");
    expect(oscMarks({ subscriber: false, meters: false, held: false })).toEqual([]);
    expect(oscMarks({ subscriber: true, meters: true, held: true }).map((m) => m.label)).toEqual(["subscribed", "meters", "held back"]);
    expect(oscMarks({ subscriber: true, meters: false, held: true }).find((m) => m.label === "held back")?.warn).toBe(true);
    expect(messagesText(1)).toBe("1 message");
    expect(messagesText(12)).toBe("12 messages");
  });

  it("keys the status's counts", () => {
    expect(oscCountKey(undefined)).toBe("");
    expect(oscCountKey(null)).toBe("");
    expect(oscCountKey({ clients: 2, subscribers: 1, refused: 0, refusedKey: 0 })).toBe("2/1/0/0");
    expect(oscCountKey({ clients: 2, subscribers: 1, refused: 1, refusedKey: 5 })).not.toBe(oscCountKey({ clients: 2, subscribers: 1, refused: 0, refusedKey: 0 }));
    // IDN keeps 16 refused senders: a new one changes the key though the count stays 16.
    expect(oscCountKey({ clients: 0, subscribers: 0, refused: 16, refusedKey: 11 })).not.toBe(oscCountKey({ clients: 0, subscribers: 0, refused: 16, refusedKey: 12 }));
  });

  it("allows a refused address by adding it to the saved allow list", () => {
    // On the read's rev: the server refuses it (409) if the surfaces changed since.
    expect(allowAddressPut(surfaces(["192.168.1.40"]), "192.168.1.77")).toEqual({
      put: { rev: 7, mackie: "X-Touch", osc: { port: 9000, allow: ["192.168.1.40", "192.168.1.77"] } },
    });
    const noMackie = { ...surfaces(["192.168.1.40"]), mackie: { connected: false } };
    expect(allowAddressPut(noMackie, "192.168.1.77")).toEqual({ put: { rev: 7, osc: { port: 9000, allow: ["192.168.1.40", "192.168.1.77"] } } });
    expect(allowAddressPut(surfaces(["192.168.1.40"]), "192.168.1.40")).toEqual({ problem: "192.168.1.40 is allowed already" });
    expect(allowAddressPut(surfaces(["192.168.1.40"], { on: false }), "192.168.1.77")).toEqual({ problem: "OSC is off" });
    const full = Array.from({ length: 32 }, (_, i) => `10.0.0.${i + 1}`);
    expect(allowAddressPut(surfaces(full), "192.168.1.77")).toEqual({ problem: "The allow list is full (32 addresses)" });
  });

  it("takes a new read into the edit fields only while nothing was typed", () => {
    const read = surfaces(["192.168.1.40"]);
    const f = surfaceFields(read);
    expect(f).toEqual({ mackieOn: true, mackiePort: "X-Touch", oscOn: true, oscPort: 9000, allowText: "192.168.1.40" });
    expect(sameFields(f, surfaceFields(read))).toBe(true);
    // Half-typed: the same list once read, but typed since, so a refresh keeps it.
    expect(sameFields({ ...f, allowText: "192.168.1.40, " }, f)).toBe(false);
    expect(sameFields({ ...f, mackiePort: "X-Tou" }, f)).toBe(false);
    expect(sameFields({ ...f, oscPort: 900 }, f)).toBe(false);
    expect(sameFields({ ...f, oscOn: false }, f)).toBe(false);
    // No Mackie port set: the first MIDI input that looks like one.
    const off = { ...read, mackie: { connected: false }, midiInputs: ["Midi Through Port-0", "X-Touch One"] };
    expect(surfaceFields(off)).toMatchObject({ mackieOn: false, mackiePort: "X-Touch One" });
  });
});

describe("Engine: the output limiter and the wait for the network", () => {
  it("sends only what changed of the limiter, its ceiling in range", () => {
    expect(outputLimiterCmd({ on: true })).toEqual({ cmd: "output_limiter", body: { on: true } });
    expect(outputLimiterCmd({ ceilingDb: -3.04 })).toEqual({ cmd: "output_limiter", body: { ceiling_db: -3 } });
    expect(outputLimiterCmd({ ceilingDb: 6 }).body).toEqual({ ceiling_db: 0 });
    expect(outputLimiterCmd({ ceilingDb: -90 }).body).toEqual({ ceiling_db: -24 });
  });

  it("reads and sets the wait", () => {
    expect(readNetWait(null)).toEqual({ mode: "auto", ms: 20 });
    expect(readNetWait({ settings: { net_wait: "ceiling", net_wait_ms: 35 } })).toEqual({ mode: "ceiling", ms: 35 });
    expect(readNetWait({ settings: { net_wait: "fixed", net_wait_ms: 8 } })).toEqual({ mode: "fixed", ms: 8 });
    expect(netWaitCmd("auto")).toEqual({ cmd: "desk", body: { net_wait: "auto" } });
    expect(netWaitCmd("ceiling")).toEqual({ cmd: "desk", body: { net_wait: "ceiling", net_wait_ms: 20 } });
    expect(netWaitCmd("ceiling", 4000).body).toEqual({ net_wait: "ceiling", net_wait_ms: 1000 });
  });

  it("names the sources that need a longer wait", () => {
    const desk = {
      lanes: [
        { tx: "STAGE-A (Stage box)", net_ms: 5, net_learned_ms: 4 },
        { tx: "BOOTH (Voice 1)", net_ms: 5, net_learned_ms: 11.2, wait_set_ms: 5, wait_needs_ms: 11.2 },
        { feed: "Program", wait_set_ms: 5, wait_needs_ms: 7 },
        null,
      ],
    };
    const short = shortWaits(desk);
    expect(short).toEqual([
      { name: "BOOTH (Voice 1)", needsMs: 12 },
      { name: "Program", needsMs: 7 },
    ]);
    expect(shortWaitText(short)).toBe("Too short, so sound drops out: BOOTH (Voice 1) needs 12 ms, Program needs 7 ms.");
    expect(shortWaits({})).toEqual([]);
    expect(shortWaitText([])).toBe("");
  });
});

describe("Engine: where sound was lost", () => {
  it("tells each place's losses, those with some first", () => {
    const places = soundPlaces({
      rate: 48000,
      lanes: [
        { tx: "STAGE-A (Stage box)", net_ms: 4, missing_samples: 0, dead_moments: 0, longest_dead_ms: 0 },
        { feed: "Vesper", net_ms: 12.24, missing_samples: 660, dead_moments: 0 },
        { tx: "BOOTH (Voice 1)", net_ms: 11, missing_samples: 62400, dead_moments: 3, longest_dead_ms: 412.4 },
        null,
      ],
      latency: { total_ms: 6.7, to_card_ms: 14.3, card_out: { delay_ms: 7.6, wanted_ms: 7.5, faults: 1, stalls: 2, missing_samples: 1 } },
      iem: { phones: [{}], late_frames: 0 },
    });
    expect(places.map((p) => [p.name, p.lost, p.wait])).toEqual([
      ["Vesper", "14 ms of sound missing", "waits 12 ms"],
      ["BOOTH (Voice 1)", "1.3 s of sound missing, its network stood still 3 times, for 412 ms at most", "waits 11 ms"],
      ["The desk's sound card", "0.1 ms of sound missing, it ran empty or was opened again once, it stood still twice", "heard after 14 ms"],
      ["STAGE-A (Stage box)", "", "waits 4 ms"],
      ["In-ears", "", ""],
    ]);
  });

  it("leaves out what the desk doesn't tell", () => {
    expect(soundPlaces(null)).toEqual([]);
    expect(soundPlaces({ latency: { card_out: null }, iem: { phones: [], late_frames: 0 } })).toEqual([]);
    expect(soundPlaces({ iem: { phones: [{}] } })).toEqual([]);
    expect(soundPlaces({ iem: { late_frames: 1 } })).toEqual([{ key: "iem", name: "In-ears", lost: "The desk sent one packet late", wait: "" }]);
  });
});
