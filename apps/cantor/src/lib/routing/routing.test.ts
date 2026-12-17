import { describe, expect, it } from "vitest";
import { levelsOf } from "../console/meters";
import { DESK_OUTPUT, addEndpointCmds, carryCmds, dbText, delayCmds, endpointLoudness, endpointMeterKey, endpointNameProblem, iemCmd, inputLabel, readIem, readInputs, readMixes, sourceCmd } from "./routing";

// The engine's state shape (synthetic): 4 channels, 8 desk outputs.
const BUS: Record<string, string[]> = {
  main: ["bus:0", "bus:1"],
  "aux:1": ["bus:2", "bus:3"],
  "aux:2": ["bus:4", "bus:5"],
  stream: ["bus:84", "bus:85"],
  headphones: ["bus:34", "bus:35"],
};

function desk() {
  return {
    name: "Cantor",
    active: [true, true, false, true],
    settings: {
      channels: [
        { name: "Kick", color: "#3b5ba0", source: 1, iem: true, link: false },
        { name: "Pastor", source: 9, iem: false, link: true },
        { name: "", source: 9, shown: false },
        { name: "Vesper", source: 63 },
      ],
      main: { name: "Main" },
      aux: [{ name: "Wedge DS" }, { name: "" }],
      groups: [],
      matrix: [],
      fx: [],
      stream: {},
      monitor: {},
      outputs: ["bus:0", "bus:1", "bus:2", "bus:3", "", "", "", ""],
      output_delay: [0, 0, 0, 0, 0, 0, 0, 0],
      endpoints: [
        { id: "e1", name: "PA", outputs: [1, 2] },
        { id: "e2", name: "Lobby", outputs: [] },
      ],
      iem_mixes: [{ id: "drums" }],
    },
    input_sources: [
      { input: 1, kind: "idn", label: "", via: "STAGE (Stage box)", via_channel: 1, origin: { kind: "network_device", device: "Stage box A", channel: "Mic 1" } },
      { input: 2, kind: "idn", label: "", via: "STAGE (Stage box)", via_channel: 2, origin: { kind: "network_device", device: "Stage box A", channel: "Mic 2" } },
      { input: 20, kind: "idn", label: "", via: "BOOTH (Voice 1)", via_channel: 1, talkers: ["Drummer"] },
      { input: 30, kind: null, label: "" },
      { input: 63, kind: "feed", label: "Vesper L", origin: { kind: "program", device: "Vesper", channel: "Program L" } },
    ],
    endpoints: [{ id: "e1", name: "PA", source: "BOOTH (Cantor PA)", channels: 2 }],
    listeners: { desk: [{ name: "Recorder", kind: "program", transport: "lan" }], e1: [{ name: "Amp rack", kind: "network_device", transport: "lan" }] },
    iem: { channels: [0], phones: [{}, {}] },
  };
}

describe("the Inputs tab", () => {
  it("groups the inputs by device, then Local, Phones talk and what nothing feeds", () => {
    const v = readInputs(desk());
    expect(v.groups.map((g) => [g.name, g.inputs.map((c) => c.input)])).toEqual([
      ["Stage box A", [1, 2]],
      ["Local", [62, 63, 64]],
      ["Phones talk", [20]],
      ["Not routed", [9]],
    ]);
    expect(v.groups[2]!.inputs[0]).toEqual({ input: 20, short: "Voice 1", label: "Phones talk · Voice 1", talkers: ["Drummer"] });
    expect(v.rows.map((r) => [r.n, r.name, r.input, r.iem, r.parked, r.pairSecond])).toEqual([
      [1, "Kick", 1, true, false, false],
      [2, "Pastor", 9, false, false, false],
      [3, "Ch 3", 9, false, true, false],
      [4, "Vesper", 63, false, false, false],
    ]);
    expect(inputLabel(v, 1)).toBe("Stage box A · Mic 1");
    expect(inputLabel(v, 63)).toBe("Vesper · program L");
    expect(inputLabel(v, 50)).toBe("Desk input 50");
    expect(sourceCmd(3, 2)).toEqual({ cmd: "channel", body: { n: 3, source: 2 } });
    expect(iemCmd(1, false)).toEqual({ cmd: "channel", body: { n: 1, iem: false } });
  });

  it("reads nothing odd from a missing state", () => {
    const v = readInputs(null);
    expect(v.rows).toEqual([]);
    expect(v.groups.map((g) => g.name)).toEqual(["Local"]);
  });
});

describe("the Mixes tab", () => {
  it("reads the endpoints, what they carry, their listeners and delays", () => {
    const m = readMixes(desk(), BUS);
    expect(m.buses.map((b) => b.id)).toEqual(["main", "aux:1", "aux:2", "stream", "headphones"]);
    expect(m.buses[2]!.name).toBe("Aux 2");
    const [pa, lobby] = m.endpoints;
    expect(pa!.buses).toEqual(["main"]);
    expect(pa!.source).toBe("BOOTH (Cantor PA)");
    expect(pa!.listeners).toEqual([{ name: "Amp rack", kind: "network_device", transport: "lan" }]);
    expect(lobby!.buses).toEqual([]);
    expect(m.deskListeners[0]!.name).toBe("Recorder");
    expect(endpointMeterKey(m, pa!)).toBe("out:0");
    expect(endpointMeterKey(m, lobby!)).toBeNull();
    // Loudness where an endpoint carries a metered bus (main, the stream bus; an aux only with
    // its loudness on); peak alone elsewhere.
    expect(m.buses.map((b) => [b.id, b.place, b.metered])).toEqual([
      ["main", 0, true],
      ["aux:1", 1, false],
      ["aux:2", 2, false],
      ["stream", 41, true],
      ["headphones", 42, false],
    ]);
    expect(endpointLoudness({ buses: ["main"] }, m.buses).map((l) => l.key)).toEqual(["lufs:0:1"]);
    expect(endpointLoudness({ buses: ["stream"] }, m.buses)).toEqual([{ key: "lufs:41:1", label: "LUFS", title: "Stream's short-term loudness" }]);
    expect(endpointLoudness({ buses: ["main", "stream"] }, m.buses).map((l) => l.label)).toEqual(["LUFS", "LUFS Stream"]);
    expect(endpointLoudness({ buses: ["aux:1"] }, m.buses)).toEqual([]);
  });

  it("shows an aux's loudness once it is metered", () => {
    const d = desk();
    (d.settings.aux[0] as Record<string, unknown>).loudness = true;
    const m = readMixes(d, BUS);
    expect(m.buses.find((b) => b.id === "aux:1")!.metered).toBe(true);
    expect(endpointLoudness({ buses: ["aux:1"] }, m.buses)).toEqual([{ key: "lufs:1:1", label: "LUFS", title: "Wedge DS's short-term loudness" }]);
    expect(endpointLoudness({ buses: ["main", "aux:1"] }, m.buses).map((l) => [l.key, l.label])).toEqual([
      ["lufs:0:1", "LUFS"],
      ["lufs:1:1", "LUFS Wedge DS"],
    ]);
  });

  it("patches a bus onto free outputs of the endpoint's own, and takes it off again", () => {
    const m = readMixes(desk(), BUS);
    const lobby = m.endpoints[1]!;
    const on = carryCmds(m, BUS, lobby, "aux:2", true);
    expect(on).toEqual({
      cmds: [
        { cmd: "output", body: { out: 7, source: "bus:4", delay: 0 } },
        { cmd: "output", body: { out: 8, source: "bus:5", delay: 0 } },
        { cmd: "endpoint", body: { id: "e2", outputs: [7, 8] } },
      ],
    });
    // Already carried: nothing to do.
    expect(carryCmds(m, BUS, m.endpoints[0]!, "main", true)).toBeNull();
    // Off: the outputs carrying it leave the endpoint.
    expect(carryCmds(m, BUS, m.endpoints[0]!, "main", false)).toEqual({ cmds: [{ cmd: "endpoint", body: { id: "e1", outputs: [] } }] });
    expect(carryCmds(m, BUS, lobby, "main", false)).toBeNull();
    expect(carryCmds(m, BUS, lobby, "nope", true)).toEqual({ error: expect.stringContaining("can't") });
  });

  it("shares the outputs carrying a bus when none are free, and says when it can't", () => {
    const d = desk();
    d.settings.outputs = ["bus:0", "bus:1", "bus:2", "bus:3", "pre:1", "pre:2", "pre:3", "pre:4"];
    const m = readMixes(d, BUS);
    expect(carryCmds(m, BUS, m.endpoints[1]!, "main", true)).toEqual({ cmds: [{ cmd: "endpoint", body: { id: "e2", outputs: [1, 2] } }] });
    expect(carryCmds(m, BUS, m.endpoints[1]!, "aux:2", true)).toEqual({ error: expect.stringContaining("No free desk outputs") });
    d.settings.endpoints[1]!.outputs = [1, 2];
    const shared = readMixes(d, BUS);
    // Outputs 1–2 are the only ones carrying main: the desk's own output hears main there too.
    expect(shared.endpoints[0]!.sharedWith).toEqual(["Lobby", DESK_OUTPUT]);
    expect(shared.endpoints[0]!.sharesDesk).toBe(true);
  });

  it("names the desk's own output only where an endpoint holds the only outputs carrying a bus", () => {
    const d = desk();
    // Main on 1–2 (the desk's) and again on 7–8, which the Lobby holds: its delay is its own.
    d.settings.outputs = ["bus:0", "bus:1", "bus:2", "bus:3", "", "", "bus:0", "bus:1"];
    d.settings.endpoints[0]!.outputs = [];
    d.settings.endpoints[1]!.outputs = [7, 8];
    let m = readMixes(d, BUS);
    expect(m.endpoints[1]!.buses).toEqual(["main"]);
    expect(m.endpoints[1]!.sharedWith).toEqual([]);
    expect(m.endpoints[1]!.sharesDesk).toBe(false);
    // The Lobby on 1–2 instead: shared with the desk's own output.
    d.settings.endpoints[1]!.outputs = [1, 2];
    d.settings.outputs = ["bus:0", "bus:1", "bus:2", "bus:3", "", "", "", ""];
    m = readMixes(d, BUS);
    expect(m.endpoints[1]!.sharedWith).toEqual([DESK_OUTPUT]);
    expect(m.endpoints[1]!.sharesDesk).toBe(true);
  });

  it("sets an endpoint's delay on every output, within 0–500 ms", () => {
    expect(delayCmds({ outputs: [3, 4] }, 120.4)).toEqual([
      { cmd: "output", body: { out: 3, delay: 120 } },
      { cmd: "output", body: { out: 4, delay: 120 } },
    ]);
    expect(delayCmds({ outputs: [3] }, 900)[0]!.body).toEqual({ out: 3, delay: 500 });
    expect(delayCmds({ outputs: [3] }, -5)[0]!.body).toEqual({ out: 3, delay: 0 });
    expect(delayCmds({ outputs: [3] }, Number.NaN)[0]!.body).toEqual({ out: 3, delay: 0 });
  });

  it("checks a new endpoint's name and adds it with the outputs carrying its bus", () => {
    expect(endpointNameProblem("  ", [])).toMatch(/name/);
    expect(endpointNameProblem("pa", ["PA"])).toMatch(/Another/);
    expect(endpointNameProblem("x".repeat(41), [])).toMatch(/40/);
    expect(endpointNameProblem("IEM", [])).toMatch(/in-ear/);
    expect(endpointNameProblem(" Cry room ", ["PA"])).toBeNull();
    const m = readMixes(desk(), BUS);
    // Bug run 2: on free outputs of its own (its delay never the desk's), as carrying a bus does.
    expect(addEndpointCmds(m, BUS, " Cry room ", "main")).toEqual([
      { cmd: "output", body: { out: 7, source: "bus:0", delay: 0 } },
      { cmd: "output", body: { out: 8, source: "bus:1", delay: 0 } },
      { cmd: "endpoint_add", body: { name: "Cry room", outputs: [7, 8] } },
    ]);
    // None free: the outputs carrying the bus, shared (and said so: `sharedWith`).
    const d = desk();
    d.settings.outputs = ["bus:0", "bus:1", "bus:2", "bus:3", "pre:1", "pre:2", "pre:3", "pre:4"];
    expect(addEndpointCmds(readMixes(d, BUS), BUS, "Cry room", "main")).toEqual([{ cmd: "endpoint_add", body: { name: "Cry room", outputs: [1, 2] } }]);
    // Neither free nor carried: no outputs yet.
    expect(addEndpointCmds(readMixes(d, BUS), BUS, "Cry room", "aux:2")).toEqual([{ cmd: "endpoint_add", body: { name: "Cry room", outputs: [] } }]);
    expect(addEndpointCmds(m, BUS, "Spare", null)).toEqual([{ cmd: "endpoint_add", body: { name: "Spare", outputs: [] } }]);
  });

  it("reads the IEM flow and says levels in short", () => {
    expect(readIem(desk())).toEqual({ channels: ["Kick"], phones: 2, mixes: 1 });
    expect(dbText(-12.34)).toBe("−12.3");
    expect(dbText(-Infinity)).toBe("−∞");
    expect(dbText(1.5)).toBe("1.5");
  });
});

describe("loudness from the meters", () => {
  it("reads every bus place's LUFS from `bus_lufs`, off where a bus isn't metered", () => {
    // 43 places of [M, S, I]: main (0), aux 3 (3, no integrated value yet), the stream bus (41).
    const values: (number | null)[] = Array(43 * 3).fill(null);
    values.splice(0, 3, -20, -21.5, -23);
    values.splice(9, 3, -30, -31, null);
    values.splice(41 * 3, 3, -14, -16.2, -17);
    const m = levelsOf([{ name: "bus_lufs", cols: 3, values }]);
    expect(m.get("lufs:0:1")).toBe(-21.5);
    expect(m.get("lufs:3:0")).toBe(-30);
    expect(m.get("lufs:3:2")).toBe(-Infinity);
    expect(m.get("lufs:41:1")).toBe(-16.2);
    expect(m.get("lufs:4:1")).toBe(-Infinity);
    expect(m.get("lufs:42:2")).toBe(-Infinity);
    expect(m.has("lufs:43:0")).toBe(false);
  });
});
