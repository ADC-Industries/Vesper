// A synthetic desk for Cantor's shots (the engine's state shape, `CantorState.desk`, as IDN's
// idn-mixer reports it: `settings`, `strips`, `snapshot`, meters places…), the commands the
// Console sends applied to it, and meters frames for the meters socket. Synthetic data only.

const CH = [
  ["Kick", "#3b5ba0"], ["Snare", "#3b5ba0"], ["Hi-hat", "#3b5ba0"], ["Tom 1", "#3b5ba0"], ["Tom 2", "#3b5ba0"], ["OH L", "#3b5ba0"], ["OH R", "#3b5ba0"],
  ["Bass DI", "#2f7d6b"], ["E-Gtr", "#2f7d6b"], ["Ac Gtr", "#2f7d6b"], ["Keys L", "#2f7d6b"], ["Keys R", "#2f7d6b"],
  ["Lead Vox", "#8b4fa8"], ["BGV 1", "#8b4fa8"], ["BGV 2", "#8b4fa8"], ["Pulpit", "#b8456b"],
  ["Handheld", "#b8456b"], ["Headset", "#b8456b"], ["Choir L", "#8b4fa8"], ["Choir R", "#8b4fa8"], ["Room L", "#4a6e8a"], ["Room R", "#4a6e8a"],
  ["Tracks L", "#6b6f7a"], ["Tracks R", "#6b6f7a"], ["Click", "#6b6f7a"], ["Talkback", "#b8456b"], ["Ch 27", ""], ["Ch 28", ""],
  ["Ch 29", ""], ["Ch 30", ""], ["Vesper", "#6b6f7a"], ["Vesper", "#6b6f7a"],
];
const AUX = ["Wedge DS", "Wedge SR", "Choir fold", "Lobby feed", "Kids room", "Hearing", "Bass pack", "Keys pack"];
/** The FX buses as a new desk has them (Vesper Cantor's plan), with the engine's effect fields. */
const FX = [
  ["Vocal reverb", { kind: "reverb", size: 0.62, damping: 0.45, predelay: 28, width: 1 }],
  ["Delay", { kind: "delay", time: 375, feedback: 0.38, tone: 7000, pingpong: true }],
  ["Chorus", { kind: "chorus", rate: 0.8, depth: 3.2 }],
  ["Room reverb", { kind: "reverb", size: 0.3, damping: 0.6, predelay: 5, width: 0.8 }],
];
/** Synthetic CLAP/VST3 plugins the stub's server lists. */
export const PLUGINS = [
  { key: "clap:/usr/lib/clap/ExampleSuite.clap#org.example.comp", name: "Example Comp", vendor: "Example Audio", format: "CLAP" },
  { key: "clap:/usr/lib/clap/ExampleSuite.clap#org.example.tape", name: "Example Echo", vendor: "Example Audio", format: "CLAP" },
  { key: "vst3:/usr/lib/vst3/Sample Space.vst3#5A1B2C3D", name: "Sample Space", vendor: "Sample Labs", format: "VST3" },
];
/** A plugin's synthetic parameters. */
export function pluginParams(key) {
  const base = PLUGINS.findIndex((p) => p.key === key);
  const names = [["Threshold", -60, 0, -18, "dB"], ["Ratio", 1, 20, 4, ":1"], ["Attack", 0.1, 100, 8, "ms"], ["Release", 5, 1000, 120, "ms"], ["Mix", 0, 1, 1, ""], ["Output", -24, 24, 0, "dB"]];
  return names.slice(0, base === 2 ? 4 : 6).map(([name, min, max, value, unit], id) => ({ id, name, min, max, default: value, value, text: unit === "" ? `${Math.round(value * 100)} %` : `${value} ${unit}` }));
}
const insert = (k, bypass = false) => ({ key: PLUGINS[k].key, name: PLUGINS[k].name, bypass, state: "" });
const MG = ["All", "Drums", "Band", "Vocals", "Speech", "Playback", "Effects", "Room"];
const DCA = ["Drums", "Band", "Vocals", "Speech", "Playback", "Effects"];

const band = (shape, freq, gain = 0) => ({ on: true, shape, freq, gain, q: 0.707 });
const flatEq = () => [band("low_shelf", 100), band("peak", 250), band("peak", 500), band("peak", 1000), band("peak", 2500), band("peak", 4000), band("peak", 6000), band("high_shelf", 10000)];
const send = (on = false, level = 0) => ({ on, level, pan: null, pre: null });
const bus = (name, extra = {}) => ({ name, color: "", eq_on: true, eq: flatEq(), comp: { on: false }, limiter: { on: false }, mute: false, fader: 0, pre: false, stereo: true, listen: false, effect: { kind: "none" }, geq: { on: false, gains: Array(31).fill(0) }, loudness: false, ...extra });
/** An FX return's sends into aux 1–16 (the engine's `aux_sends`) with `on` ones: [aux, dB]. */
const auxSends = (on) => Array.from({ length: 16 }, (_, i) => {
  const hit = on.find(([a]) => a === i + 1);
  // An untouched send as the engine has it: off at 0 dB.
  return hit ? { on: true, level: hit[1], pre: null, pan: null } : { on: false, level: 0, pre: null, pan: null };
});
/** A matrix's sources (the engine's order: main, aux 1–16, groups 1–8, FX 1–8) with `on` ones: [place, dB]. */
const sources = (on) => Array.from({ length: 33 }, (_, i) => {
  const hit = on.find(([p]) => p === i);
  return hit ? { on: true, level: hit[1], pre: null, pan: null } : { on: false, level: 0, pre: null, pan: null };
});
/** A room's tuning on a graphic EQ: a few cuts around feedback-prone bands. */
const tuned = () => ({ on: true, gains: Array.from({ length: 31 }, (_, k) => ({ 4: -2, 8: -3.5, 9: -1.5, 14: -4, 17: 2, 20: -6, 21: -2.5, 24: 1.5, 26: -3, 29: -4.5, 30: -8 })[k] ?? 0) });

/** A new desk (32 channels, the IDN counts). */
export function newDesk() {
  const channels = CH.map(([name, color], i) => {
    const n = i + 1;
    const drum = n <= 7, vox = (n >= 13 && n <= 15) || n === 19 || n === 20, speech = n >= 16 && n <= 18;
    const eq = flatEq();
    if (drum || vox || speech) {
      eq[1].gain = -((n * 7) % 5) - 1;
      eq[4].gain = ((n * 3) % 4) + 1;
    }
    return {
      name: n === 29 ? "Phones talk" : name, color: n === 29 ? "#b9772a" : color, source: ({ 26: 62, 29: 40, 31: 63, 32: 64 })[n] ?? null, shown: n <= 26 || n === 29 || n >= 31 ? true : false,
      trim: 0, polarity: false, delay: 0, hpf: drum && n > 2 ? 100 : vox || speech ? 120 : 0, lpf: 0,
      gate: { on: drum }, eq_on: n < 21 || n > 30, eq,
      comp: { on: vox || speech || n === 8 },
      deesser: { on: n === 13, freq: 6500, threshold: -32, range: 6, split: true },
      limiter: { on: n === 16, ceiling: -3, release: 60 },
      denoise: n === 16 || n === 17, denoise_amount: n === 16 ? 80 : 100,
      inserts: n === 13 ? [insert(0), insert(1, true)] : [], insert_point: "post",
      mute: n >= 27 && n <= 30, fader: n >= 27 && n <= 30 ? -144 : -((n * 37) % 14) - (n === 13 ? -2 : 1),
      pan: ({ 6: -0.8, 7: 0.8, 9: -0.4, 10: 0.3, 11: -0.7, 12: 0.7, 14: -0.3, 15: 0.3, 19: -0.6, 20: 0.6, 21: -1, 22: 1, 23: -1, 24: 1, 31: -1, 32: 1 })[n] ?? 0,
      link: n === 31 || n === 11 || n === 21 || n === 23, solo: false,
      sends: Array.from({ length: 16 }, (_, k) => (k === 0 && (vox || n >= 8 && n <= 12) ? send(true, -8 - (n % 5)) : k === 1 && (n === 13 || drum) ? send(true, -12) : k === 2 && (n === 19 || n === 20 || n === 10) ? send(true, -6) : k === 5 && (speech || vox) ? send(true, -4) : send())),
      fx_sends: Array.from({ length: 8 }, (_, k) => (k === 0 && (vox || n === 10) ? send(true, -14) : k === 1 && n === 13 ? { ...send(true, -18), tap: "pre_fader" } : k === 3 && (drum || speech) ? send(true, -20) : send())),
      stream: send(n < 27 || n > 30, n === 21 || n === 22 ? -6 : 0),
      dca: Array.from({ length: 16 }, (_, k) => (k === 0 && drum) || (k === 1 && n >= 8 && n <= 12) || (k === 2 && vox) || (k === 3 && speech) || (k === 4 && (n >= 23 && n <= 25 || n >= 31))),
      main: true, groups: Array(8).fill(false),
      mute_groups: Array.from({ length: 8 }, (_, k) => k === 0 || (k === 1 && drum) || (k === 2 && n >= 8 && n <= 12) || (k === 3 && vox) || (k === 4 && speech) || (k === 5 && (n >= 23 && n <= 25))),
      safe: false, iem: n <= 15 || n === 19 || n === 20 || n === 23 || n === 24 || n === 25,
      // Cantor Live 2: the speech microphones in the auto-mix.
      automix: speech, automix_weight: n === 16 ? 3 : 0,
    };
  });
  return {
    channels,
    main: bus("Main", { fader: -2, geq: tuned(), comp: { on: true, threshold: -14, ratio: 2, attack: 20, release: 200, knee: 6, makeup: 1 }, limiter: { on: true, ceiling: -1, release: 50 } }),
    aux: Array.from({ length: 16 }, (_, k) => bus(AUX[k] ?? `Aux ${k + 1}`, { pre: true, stereo: k >= 4, fader: k < 6 ? -3 - k : 0, color: k < 3 ? "#247a76" : "", ...(k === 1 ? { feedback: "notch" } : {}), ...(k === 0 ? { geq: { on: true, gains: Array.from({ length: 31 }, (_, j) => ({ 10: -3, 11: -5, 12: -2, 19: -4, 22: -6, 23: -3 })[j] ?? 0) } } : {}) })),
    groups: Array.from({ length: 8 }, (_, k) => bus(["Drums", "Band", "Vocals"][k] ?? `Group ${k + 1}`)),
    matrix: Array.from({ length: 8 }, (_, k) => bus(["Lobby", "Cry room", "Overflow"][k] ?? `Matrix ${k + 1}`, { sources: sources([[[0, -3]], [[0, -6], [4, 0]], [[0, 0], [25, -10]]][k] ?? []) })),
    // The vocal reverb goes into both wedges (aux 1–2) and the choir fold (aux 3).
    fx: Array.from({ length: 8 }, (_, k) => bus(FX[k]?.[0] ?? `FX ${k + 1}`, { effect: structuredClone(FX[k]?.[1] ?? { kind: "none" }), inserts: [], fader: k < 4 ? -6 : 0, to_main: true, aux_sends: auxSends(k === 0 ? [[1, -8], [2, -10], [3, -14]] : []) })),
    dca: Array.from({ length: 16 }, (_, k) => ({ name: DCA[k] ?? `DCA ${k + 1}`, fader: k === 2 ? 2 : 0, mute: false, color: "" })),
    mute_groups: MG.map((name) => ({ name, on: false, color: "" })),
    talkback: { channel: 26, on: false, level: 0, aux: Array(16).fill(true), main: false, dim_main: -10, to_iem: true },
    monitor: bus("Headphones", { fader: -8 }),
    stream: bus("Stream"),
    solo_afl: false,
    net_wait: "auto",
    net_wait_ms: 20,
    automix: true,
    outputs: newPatch(),
    output_delay: Array(64).fill(0).map((_, i) => (i === 36 || i === 37 ? 35 : 0)),
    endpoints: [
      { id: "e1", name: "PA", outputs: [1, 2] },
      { id: "e2", name: "Wedges", outputs: [3, 4, 5, 6] },
      { id: "e3", name: "Lobby", outputs: [37, 38] },
      { id: "e4", name: "Hearing loop", outputs: [13, 14] },
      { id: "e5", name: "Stream PC", outputs: [53, 54] },
    ],
    iem_mixes: [
      { id: "drums", name: "Drums", master_db: 0, channels: { 1: { level_db: 0, pan: 0, mute: false, solo: false }, 2: { level_db: -4, pan: 0, mute: false, solo: false }, 9: { level_db: -10, pan: -0.4, mute: false, solo: false }, 13: { level_db: -6, pan: 0, mute: false, solo: false }, 19: { level_db: -12, pan: 0, mute: true, solo: false } } },
      { id: "keys", name: "Keys", master_db: -2, channels: { 1: { level_db: -14, pan: 0, mute: false, solo: false }, 10: { level_db: 0, pan: 0.3, mute: false, solo: false }, 13: { level_db: -3, pan: 0, mute: false, solo: false } } },
    ],
    block: 64,
  };
}

/** A new desk's output patch (the engine's: main, aux 1–8, headphones, groups, matrix 1–4, FX
 *  1–4 returns on outputs 1–52; here also the stream bus on 53–54). `bus:J` in processing order. */
function newPatch() {
  const p = Array(64).fill("");
  const put = (at, j) => ((p[at - 1] = `bus:${j}`), (p[at] = `bus:${j + 1}`));
  put(1, 0);
  for (let k = 1; k <= 8; k++) put(1 + 2 * k, 2 * k);
  put(19, 34);
  for (let k = 1; k <= 8; k++) put(19 + 2 * k, 34 + 2 * k);
  for (let k = 1; k <= 4; k++) put(35 + 2 * k, 50 + 2 * k);
  for (let k = 1; k <= 4; k++) put(43 + 2 * k, 66 + 2 * k);
  put(53, 84);
  return p;
}

/** Each bus's patch sources (`CantorState.busSources`), as the server numbers them. */
export function busSources() {
  const out = { main: ["bus:0", "bus:1"], stream: ["bus:84", "bus:85"], headphones: ["bus:34", "bus:35"] };
  const two = (j) => [`bus:${j}`, `bus:${j + 1}`];
  for (let k = 1; k <= 16; k++) out[`aux:${k}`] = two(2 * k);
  for (let k = 1; k <= 8; k++) out[`group:${k}`] = two(34 + 2 * k);
  for (let k = 1; k <= 8; k++) out[`matrix:${k}`] = two(50 + 2 * k);
  for (let k = 1; k <= 8; k++) out[`fx:${k}`] = two(66 + 2 * k);
  return out;
}

/** The sources the desk can take, its receiver and the routes onto it (`GET
 *  /api/v1/cantor/sources`, from the engine's routing data). */
export function siteSources(c) {
  const routes = [];
  for (const x of c ? deskState(c).input_sources : []) {
    if (x.kind === "idn" && x.via && !/\(Voice\b/.test(x.via)) routes.push({ input: x.input, source: x.via, sourceChannel: (x.via_channel ?? 1) - 1 });
  }
  for (const [input, r] of c?.routes ?? []) if (!routes.some((x) => x.input === input)) routes.push({ input, source: r.source, sourceChannel: r.ch });
  routes.sort((a, b) => a.input - b.input);
  return {
    site: true,
    receiver: "Cantor",
    inputs: 64,
    routes,
    sources: [
      { name: "STAGE-A (Stage box)", channels: 16, machine: "STAGE-A", device: "Stage box A", kind: "network_device", channelNames: [] },
      { name: "STAGE-B (Stage box)", channels: 16, machine: "STAGE-B", device: "Stage box B", kind: "network_device", channelNames: [] },
      { name: "LOFT (Choir mics)", channels: 2, machine: "LOFT", device: "Loft interface", kind: "sound_card", channelNames: ["Choir L", "Choir R"] },
      { name: "REC-PC (Playback)", channels: 4, machine: "REC-PC", device: "Recording PC", kind: "program", channelNames: [] },
    ],
  };
}

/** Bus strip places as the engine numbers them (meters' `out` rows; desk outputs). */
function strips(s) {
  const room = (x) => ({ learned: !!x?.denoise_print, learning: !!x?.learning });
  const of = (kind, k) => ({ main: s.main, stream: s.stream, headphones: s.monitor, aux: s.aux[k - 1], group: s.groups[k - 1], matrix: s.matrix[k - 1], fx: s.fx[k - 1] })[kind];
  const out = s.channels.map((c, i) => ({ kind: "channel", index: i + 1, input: i + 1, label: c.name, meter: { ch: i }, ...room(c) }));
  const add = (kind, index, rows, outputs, gr) => out.push({ kind, index, meter: { bus_gr: gr, out: rows }, outputs, ...room(of(kind, index)) });
  add("main", 1, [0, 1], [1, 2], 0);
  for (let k = 1; k <= 16; k++) add("aux", k, [2 * k, 2 * k + 1], k <= 8 ? [2 * k + 1, 2 * k + 2] : [], k);
  for (let k = 1; k <= 8; k++) add("group", k, [34 + 2 * k, 35 + 2 * k], [19 + 2 * k, 20 + 2 * k], 16 + k);
  for (let k = 1; k <= 8; k++) add("matrix", k, [50 + 2 * k, 51 + 2 * k], k <= 4 ? [35 + 2 * k, 36 + 2 * k] : [], 24 + k);
  for (let k = 1; k <= 8; k++) add("fx", k, [66 + 2 * k, 67 + 2 * k], k <= 4 ? [43 + 2 * k, 44 + 2 * k] : [], 32 + k);
  add("stream", 1, [84, 85], [], 41);
  add("headphones", 1, [34, 35], [19, 20], 42);
  s.dca.forEach((d, k) => out.push({ kind: "dca", index: k + 1, meter: null }));
  return out;
}

/** The desk's state as `GET /api/v1/cantor` answers it. */
/** The network sources the desk waits for: the booth's needs 11 ms, so a shorter wait is named. */
function lanes(s) {
  return [["STAGE-A (Stage box)", 4], ["STAGE-B (Stage box)", 5], ["BOOTH (Voice 1)", 11]].map(([tx, needs]) => {
    const ms = s.net_wait === "fixed" ? s.net_wait_ms : s.net_wait === "ceiling" ? Math.min(needs, s.net_wait_ms) : needs;
    const booth = tx.startsWith("BOOTH");
    return { tx, net_ms: ms, net_learned_ms: needs, missing_samples: booth ? 1968 : 0, dead_moments: booth ? 2 : 0, longest_dead_ms: booth ? 240 : 0, ...(ms < needs ? { wait_set_ms: ms, wait_needs_ms: needs } : {}) };
  });
}

/** What the plugins cost (one block is 1333 µs at 64 samples): the first of a chain is heavy. */
function pluginStrips(s) {
  const cost = (p, i) => ({ index: i, name: p.name, block_us: p.bypass ? 0 : i === 0 ? 460 : 60, block_worst_us: p.bypass ? 0 : i === 0 ? 910 : 140, over_share: i === 0 ? 2 : 0 });
  const of = (list, kind) => list.flatMap((x, i) => ((x.inserts ?? []).length ? [{ strip: `${kind} ${i + 1}`, late_blocks: 0, plugins: x.inserts.map(cost) }] : []));
  return [...of(s.channels, "channel"), ...of(s.fx, "fx")];
}

export function deskState(c) {
  const s = c.desk;
  const inputs = s.channels.map((_, i) => ({
    input: i + 1,
    kind: "idn",
    label: "",
    via: i < 16 ? "STAGE-A (Stage box)" : "STAGE-B (Stage box)",
    via_channel: (i % 16) + 1,
    origin: { kind: "network_device", device: i < 16 ? "Stage box A" : i < 25 ? "Stage box B" : "", channel: `Mic ${(i % 16) + 1}` },
  })).filter((x) => x.origin.device);
  inputs.push({ input: 40, kind: "idn", label: "", via: "BOOTH (Voice 1)", via_channel: 1, talkers: ["Drums"] });
  inputs.push({ input: 63, kind: "feed", label: "Vesper L", origin: { kind: "program", device: "Vesper", channel: "Program L" } });
  inputs.push({ input: 64, kind: "feed", label: "Vesper R", origin: { kind: "program", device: "Vesper", channel: "Program R" } });
  const L = (name, kind) => ({ name, kind, transport: "lan" });
  return {
    name: "Cantor",
    version: c.version,
    settings: s,
    endpoints: s.endpoints.map((e) => ({ id: e.id, name: e.name, source: `BOOTH (Cantor ${e.name})`, channels: e.outputs.length })),
    listeners: {
      desk: [L("Recording PC", "program")],
      e1: [L("Amp rack", "network_device")],
      e2: [L("Stage box A", "network_device")],
      e3: [L("Lobby speaker node", "network_device")],
      e4: [L("Hearing loop amp", "sound_card")],
      e5: [L("Livestream PC", "program"), L("Transept", "switcher")],
    },
    clock: { source: "site", in_use: "site", held_s: null },
    strips: strips(s),
    active: s.channels.map((ch) => ch.shown !== false),
    snapshot: c.activeSnapshot ? { name: c.activeSnapshot, changed: !!c.changed } : null,
    snapshots: c.snapshots,
    presets: c.presets ?? [],
    starters: [
      { name: "Spoken service", about: "Pulpit, lectern and handheld microphones with low cuts and gentle compression; music playback; a speech DCA and mute group." },
      { name: "Worship band", about: "Drums, bass, guitars, keys and vocals named and coloured, with stereo pairs, low cuts, compressors, band and vocal DCAs and mute groups." },
    ],
    any_solo: s.channels.some((ch) => ch.solo),
    dsp_load_pct: 31,
    lanes: lanes(s),
    plugins: { strips: pluginStrips(s) },
    plugins_load_pct: pluginStrips(s).length ? (pluginStrips(s).flatMap((x) => x.plugins).reduce((t, p) => t + p.block_us, 0) / (((c.runningBlock ?? 64) / 48000) * 1e6)) * 100 : null,
    latency_ms: 1.33,
    latency: { total_ms: 6.7, measured: null, to_card_ms: 14.3, card_out: { delay_ms: 7.6, wanted_ms: 7.6, faults: 0, stalls: 0, falls_at_once: 0, rises: 1, missing_samples: 0 } },
    block: c.runningBlock ?? 64,
    rate: 48000,
    input_sources: inputs,
    preamp: c.preamps ?? s.channels.map(() => null),
    record: c.record ? { ...c.record, markers: (c.record.markers ?? []).map((m) => ({ id: m.id, at_s: m.at, name: m.name, color: m.color ?? null, kind: m.kind ?? null, by: m.by ?? null })) } : null,
    soundcheck: c.soundcheck ? { ...c.soundcheck, live: [...c.soundcheck.live] } : null,
    iem: {
      channels: s.channels.filter((ch) => ch.iem).map((_, i) => i),
      phones: [{}, {}, {}],
      late_frames: 4,
      // Who listens (the phones' site names: Phones' synthetic devices).
      mixes: [
        { id: "drums", who: [{ name: "phone:p1", user: "phone:p1" }, { name: "phone:p3", user: "phone:p3" }] },
        { id: "keys", who: [{ name: "phone:p2", user: "phone:p2" }] },
      ],
    },
  };
}

const merge = (into, patch) => {
  for (const [k, v] of Object.entries(patch)) {
    if (v === null) continue;
    if (Array.isArray(v) && Array.isArray(into[k])) v.forEach((x, i) => (x === null ? null : x && typeof x === "object" && into[k][i] && typeof into[k][i] === "object" ? merge(into[k][i], x) : (into[k][i] = x)));
    else if (v && typeof v === "object" && into[k] && typeof into[k] === "object") merge(into[k], v);
    else into[k] = v;
  }
  return into;
};

/** Applies the Console's commands to the stub's desk (`c.desk`); throws on one it doesn't know. */
export function applyCommands(c, commands) {
  const s = c.desk;
  commands.forEach(({ cmd, body }, i) => {
    const b = { ...(body ?? {}) };
    const addr = b.bus;
    const busOf = () => (addr === "main" ? s.main : addr === "stream" ? s.stream : addr === "headphones" ? s.monitor : s.aux[addr - 1]);
    switch (cmd) {
      case "channel": {
        const n = b.n;
        delete b.n;
        merge(s.channels[n - 1], b);
        break;
      }
      case "send":
        merge(s.channels[b.n - 1].sends[b.bus - 1], { on: b.on, level: b.level });
        break;
      case "bus":
        delete b.bus;
        merge(busOf() ?? {}, b);
        break;
      case "group":
      case "matrix":
      case "fx": {
        const list = cmd === "group" ? s.groups : cmd === "matrix" ? s.matrix : s.fx;
        const k = b[cmd];
        delete b[cmd];
        merge(list[k - 1], b);
        break;
      }
      case "dca": {
        const k = b.dca;
        delete b.dca;
        merge(s.dca[k - 1], b);
        break;
      }
      case "mute_group":
        s.mute_groups[b.group - 1].on = !!b.on;
        break;
      case "clear_solo":
        for (const ch of s.channels) ch.solo = false;
        break;
      case "desk":
        for (const key of ["last_stage", "record_buffer_s"]) if (key in b) throw new Error(`command ${i + 1} (desk): ${key} isn't offered`);
        if (("net_wait" in b || "net_wait_ms" in b) && c.role !== "admin") throw Object.assign(new Error(`command ${i + 1} (desk): for the site's admins`), { status: 403 });
        merge(s, b);
        break;
      case "output":
        if (b.source !== undefined) s.outputs[b.out - 1] = b.source;
        if (b.delay !== undefined) {
          if (b.delay < 0 || b.delay > 500) throw new Error(`command ${i + 1} (output): a delay is 0 to 500 ms`);
          s.output_delay[b.out - 1] = b.delay;
        }
        break;
      case "endpoint_add":
        s.endpoints.push({ id: `e${s.endpoints.reduce((m, e) => Math.max(m, Number(e.id.slice(1))), 0) + 1}`, name: b.name, outputs: b.outputs ?? [] });
        break;
      case "endpoint": {
        const e = s.endpoints.find((x) => x.id === b.id);
        if (!e) throw new Error(`command ${i + 1} (endpoint): no endpoint ${b.id}`);
        if (b.name !== undefined) e.name = b.name;
        if (b.outputs !== undefined) e.outputs = b.outputs;
        break;
      }
      case "endpoint_remove":
        s.endpoints = s.endpoints.filter((x) => x.id !== b.id);
        break;
      case "route": {
        // Onto the desk's own receiver only (the engine refuses other routes).
        if (b.receiver !== "Cantor") throw new Error(`command ${i + 1} (route): not this desk's receiver`);
        c.routes ??= new Map();
        for (const ch of b.changes ?? []) {
          if (ch.tx) c.routes.set(ch.ch + 1, { source: ch.tx, ch: ch.tx_ch ?? 0 });
          else c.routes.delete(ch.ch + 1);
        }
        break;
      }
      case "identify_input":
      case "identify_receiver":
        break;
      case "feedback_clear": {
        const key = b.bus === undefined ? null : typeof b.bus === "number" ? `aux ${b.bus}` : String(b.bus);
        c.feedback = (c.feedback ?? []).filter((f) => key !== null && f.bus !== key);
        break;
      }
      case "starter":
        if (!["Spoken service", "Worship band"].includes(b.name)) throw new Error(`command ${i + 1} (starter): the desk has no starter named "${b.name}"`);
        if (!c.snapshots.includes(`Before ${b.name}`)) c.snapshots.push(`Before ${b.name}`);
        c.offerStarters = false;
        break;
      case "starters_dismiss":
        c.offerStarters = false;
        break;
      case "layers":
        if (c.role !== "admin") throw Object.assign(new Error(`command ${i + 1} (layers): for the site's admins`), { status: 403 });
        c.layers = b.layers;
        c.configVersion = (c.configVersion ?? 0) + 1;
        break;
      case "output_limiter":
        if (c.role !== "admin") throw Object.assign(new Error(`command ${i + 1} (output_limiter): for the site's admins`), { status: 403 });
        if (b.ceiling_db !== undefined && !(b.ceiling_db >= -24 && b.ceiling_db <= 0)) throw new Error(`command ${i + 1} (output_limiter): the ceiling is -24 to 0 dBFS`);
        c.outputLimiter = { on: b.on ?? c.outputLimiter.on, ceilingDb: b.ceiling_db ?? c.outputLimiter.ceilingDb };
        c.configVersion = (c.configVersion ?? 0) + 1;
        break;
      case "recall_defaults":
        if (b.scope) c.recallScope = b.scope;
        if (b.fade_s !== undefined) c.defaultFadeS = b.fade_s ?? 0.2;
        c.configVersion = (c.configVersion ?? 0) + 1;
        break;
      case "wedges":
        c.wedges = b.aux;
        c.configVersion = (c.configVersion ?? 0) + 1;
        break;
      case "packs":
        c.packs = b.aux;
        for (const d of c.voice.devices) d.packs = d.packs.filter((n) => b.aux.includes(n));
        c.configVersion = (c.configVersion ?? 0) + 1;
        break;
      case "talkback_channel":
        s.talkback.channel = b.n;
        break;
      case "snapshot_recall":
        if (!c.snapshots.includes(b.name)) throw new Error(`command ${i + 1} (snapshot_recall): no snapshot "${b.name}"`);
        c.activeSnapshot = b.name;
        c.changed = false;
        break;
      case "snapshot_save":
        if (c.role !== "admin") throw Object.assign(new Error(`command ${i + 1} (snapshot_save): for the site's admins`), { status: 403 });
        if (!c.snapshots.includes(b.name)) c.snapshots.push(b.name);
        c.activeSnapshot = b.name;
        c.changed = false;
        break;
      case "snapshot_delete":
        c.snapshots = c.snapshots.filter((n) => n !== b.name);
        if (c.activeSnapshot === b.name) c.activeSnapshot = undefined;
        break;
      case "preamp": {
        const p = c.preamps?.[b.n - 1];
        if (!p) throw new Error(`command ${i + 1} (preamp): channel ${b.n}'s input carries no preamp`);
        if (b.gain_db !== undefined) p.gain_db = b.gain_db;
        if (b.phantom !== undefined) p.phantom = b.phantom;
        if (b.invert !== undefined) p.invert = b.invert;
        break;
      }
      case "preset_save":
        c.presets = c.presets ?? [];
        if (!c.presets.includes(b.name)) c.presets.push(b.name);
        break;
      case "preset_load":
        if (!(c.presets ?? []).includes(b.name)) throw new Error(`command ${i + 1} (preset_load): no preset "${b.name}"`);
        break;
      case "preset_delete":
        c.presets = (c.presets ?? []).filter((n) => n !== b.name);
        break;
      case "copy_channel": {
        const from = s.channels[b.from - 1];
        const to = s.channels[b.n - 1];
        for (const k of ["polarity", "delay", "hpf", "lpf", "gate", "eq_on", "eq", "comp", "deesser", "limiter"]) to[k] = structuredClone(from[k]);
        break;
      }
      case "channel_reset": {
        const fresh = newDesk().channels[b.n - 1];
        const ch = s.channels[b.n - 1];
        Object.assign(ch, { ...fresh, name: ch.name, color: ch.color, source: ch.source, link: ch.link, safe: ch.safe });
        break;
      }
      case "insert": {
        const strip = b.channel ? s.channels[b.channel - 1] : b.fx ? s.fx[b.fx - 1] : null;
        if (!strip) throw new Error(`command ${i + 1} (insert): no such strip`);
        const list = (strip.inserts ??= []);
        if (b.op === "add") {
          const p = PLUGINS.find((x) => x.key === b.key);
          if (!p) throw new Error(`command ${i + 1} (insert): no plugin "${b.key}"`);
          list.push({ key: p.key, name: b.name ?? p.name, bypass: false, state: "" });
        } else if (!list[b.index]) throw new Error(`command ${i + 1} (insert): no plugin at ${b.index}`);
        else if (b.op === "remove") list.splice(b.index, 1);
        else if (b.op === "bypass") list[b.index].bypass = !!b.on;
        else if (b.op === "move") list.splice(b.to, 0, ...list.splice(b.index, 1));
        break;
      }
      case "denoise_learn": {
        const strip = b.channel ? s.channels[b.channel - 1] : b.group ? s.groups[b.group - 1] : b.matrix ? s.matrix[b.matrix - 1] : b.fx ? s.fx[b.fx - 1] : busOf();
        if (!strip?.denoise || strip.denoise_kind !== "low_delay") throw new Error(`command ${i + 1} (denoise_learn): switch the strip's low-delay noise suppression on first`);
        strip.learning = b.step === "start";
        if (b.step !== "start") strip.denoise_print = b.step === "stop" ? "00ff" : "";
        break;
      }
      case "plugin_set":
      case "loudness_reset":
        break;
      case "iem_mix": {
        const m = s.iem_mixes.find((x) => x.id === b.id);
        if (!m) throw new Error(`command ${i + 1} (iem_mix): no mix "${b.id}"`);
        if (b.name !== undefined) m.name = b.name;
        if (b.master_db !== undefined) m.master_db = b.master_db;
        m.channels ??= {};
        for (const [k, e] of Object.entries(b.channels ?? {})) {
          if (e === null) delete m.channels[k];
          else m.channels[k] = { level_db: 0, pan: 0, mute: false, solo: false, ...(m.channels[k] ?? {}), ...e };
        }
        break;
      }
      case "talk": {
        // Vesper's own (protocol README, Cantor): on, and where it goes.
        const t = s.talkback;
        if (b.on !== undefined) t.on = b.on;
        if (b.room !== undefined) t.main = b.room;
        if (b.in_ears !== undefined) t.to_iem = b.in_ears;
        if (b.dim_db !== undefined) t.dim_main = b.dim_db;
        if (b.wedges !== undefined) t.aux = t.aux.map(() => b.wedges);
        break;
      }
      // Cantor Live: recording and the virtual soundcheck (synthetic; no sound).
      case "record_start": {
        if (c.soundcheck) throw Object.assign(new Error(`command ${i + 1} (record_start): a soundcheck plays a recording: end the soundcheck before recording`), { status: 409 });
        const chans = b.channels ?? s.channels.map((ch, k) => (ch.shown !== false ? k + 1 : 0)).filter(Boolean);
        const name = b.name ?? "2026-12-16 10.30";
        c.recordingStopped = null;
        c.record = { folder: name, seconds: 0, bytes: 0, tracks: chans.length, channels: chans, dropped_blocks: 0, error: null };
        break;
      }
      case "recording_stopped_dismiss":
        if (c.recordingStopped?.id === b.id) c.recordingStopped = null;
        if (c.restarted?.id === b.id) c.restarted = null;
        break;
      case "record_stop": {
        const r = c.record;
        if (!r) break;
        c.record = null;
        c.recordings.unshift({
          name: r.folder, title: r.folder, place: "library", started: "2026-12-16 10.30", seconds: Math.max(r.seconds, 754.2), bytes: 1_200_000_000,
          tracks: r.channels.map((n) => ({ channel: n, name: s.channels[n - 1].name || `Ch ${n}` })), growing: false, peaks: true, libraryId: `id-${c.recordings.length}`,
        });
        break;
      }
      case "soundcheck":
        if (b.name && c.record) throw Object.assign(new Error(`command ${i + 1} (soundcheck): a recording is being made: stop the recording before the soundcheck`), { status: 409 });
        if (!b.name) c.soundcheck = null;
        else {
          const r = c.recordings.find((x) => x.name === b.name);
          if (!r) throw new Error(`command ${i + 1} (soundcheck): no recording "${b.name}"`);
          c.soundcheck = { name: r.name, playing: false, position: 0, seconds: r.seconds, loop: false, section: null, inputs: r.tracks.map((t) => t.channel), live: c.soundcheck?.live ?? s.channels.map(() => false), tracks: r.tracks.map((t) => `${t.name} → In ${t.channel}`), ended: false, error: null, underruns: 0 };
        }
        break;
      case "soundcheck_transport": {
        const sc = c.soundcheck;
        if (!sc) throw new Error(`command ${i + 1} (soundcheck_transport): no soundcheck`);
        if (b.action === "play") sc.playing = true;
        if (b.action === "pause") sc.playing = false;
        if (b.action === "locate") sc.position = b.seconds;
        if (b.action === "loop") sc.loop = !!b.on;
        break;
      }
      case "soundcheck_live":
        if (!c.soundcheck) throw new Error(`command ${i + 1} (soundcheck_live): no soundcheck`);
        c.soundcheck.live[b.n - 1] = !!b.live;
        break;
      case "soundcheck_loop":
        if (!c.soundcheck) throw new Error(`command ${i + 1} (soundcheck_loop): no soundcheck`);
        c.soundcheck.section = b.on === false ? null : { from: b.from, to: b.to, speed: b.speed ?? 1 };
        if (c.soundcheck.section && (c.soundcheck.position < b.from || c.soundcheck.position >= b.to)) c.soundcheck.position = b.from;
        break;
      // Cantor Live 3: Vesper's own setting.
      case "auto_markers":
        c.autoMarkers = b.on !== false;
        break;
      case "snapshot_from_recording":
        if (c.snapshots.includes(b.name)) throw new Error(`the desk keeps a snapshot named "${b.name}" already: choose another name`);
        c.snapshots.push(b.name);
        break;
      default:
        throw new Error(`command ${i + 1} (${cmd}): not taken`);
    }
    if (!/^(snapshot_|record_|soundcheck|auto_markers)/.test(cmd)) c.changed = true;
  });
  c.version++;
}

/** A meters frame ("CMTR", protocol README) with lively synthetic levels at time `t` (s), and
 *  channel `rta`'s spectrum (120 bands) when asked for. */
export function meterFrame(c, seq, t, rta = null) {
  const s = c.desk;
  const wave = (k, base) => base + 6 * Math.sin(t * 3.1 + k * 1.7) + 3 * Math.sin(t * 7.3 + k);
  const ch = s.channels.flatMap((x, i) => {
    const live = x.shown !== false && !x.mute && i < 26;
    const inp = live ? wave(i, -24 + (i % 5) * 2) : -144;
    const out = live && x.fader > -144 ? Math.min(-1, inp + x.fader) : -144;
    const gr = x.comp?.on && live ? Math.max(0, 4 + 3 * Math.sin(t * 2 + i)) : 0;
    return [inp, inp - 6, out, out - 6, x.gate?.on && live ? 1 : 0, gr, 0, 0];
  });
  const outRows = Array.from({ length: 86 }, (_, r) => {
    const v = r === 84 || r === 85 ? wave(r, -16) : r < 2 ? wave(r, -12) : r < 14 ? wave(r, -20) : r === 34 || r === 35 ? wave(r, -18) : r >= 68 && r < 76 ? wave(r, -28) : -144;
    return [v, v - 6];
  }).flat();
  // Per bus strip (main, aux, groups, matrix, FX, stream, headphones): [comp GR, limiter GR].
  const busGr = Array.from({ length: 43 }, (_, r) => {
    const b = r === 0 ? s.main : null;
    return b?.comp?.on ? [Math.max(0, 3 + 2.5 * Math.sin(t * 1.7)), b.limiter?.on ? Math.max(0, 1.5 * Math.sin(t * 4.1)) : 0] : [0, 0];
  }).flat();
  // Blocks the plugins didn't finish in time, running counts since the desk started (as the
  // engine counts them; the server sends them modulo 3000): Lead Vox's chain keeps running late,
  // channel 3's was late once long ago (a steady count: no warning); FX 5's plugins run late.
  const late = s.channels.map((x, i) => (i === 12 && (x.inserts ?? []).some((p) => !p.bypass) ? Math.floor(t * 4) % 3000 : i === 2 ? 7 : 0));
  // Per bus place (0 main, 1–16 aux, 17–24 groups, 25–32 matrix, 33–40 FX, 41 stream, 42 headphones).
  const busLate = Array.from({ length: 43 }, (_, r) => (r === 37 && (s.fx[4]?.inserts ?? []).some((p) => !p.bypass) ? Math.floor(t * 2) % 3000 : 0));
  // Per bus place: [M, S, I] LUFS where the bus is metered (main and the stream bus always,
  // another bus with its `loudness` on), null elsewhere.
  const strips = [s.main, ...s.aux, ...s.groups, ...s.matrix, ...s.fx, s.stream, s.monitor];
  const busLufs = strips.flatMap((b, r) => {
    if (r === 0) return [-19 + 3 * Math.sin(t * 1.3), -21.5 + Math.sin(t * 0.4), -22.8];
    if (r === 41) return [-15 + 2 * Math.sin(t * 1.1), -16.2 + Math.sin(t * 0.3), -16.9];
    if (!b?.loudness) return [null, null, null];
    return [-24 + 3 * Math.sin(t * 1.7 + r), -25.5 + Math.sin(t * 0.5 + r), -26.1 + (r % 3)];
  });
  const sections = [
    ["ch", 8, ch],
    ["late", late.length, late],
    ["bus_late", busLate.length, busLate],
    ["out", 2, outRows],
    ["bus_gr", 2, busGr],
    ["bus_lufs", 3, busLufs],
  ];
  if (rta) {
    // A voice-like spectrum: a body around 200 Hz–1 kHz, presence at 3 kHz, falling above.
    const bands = Array.from({ length: 120 }, (_, k) => {
      const oct = (k / 120) * Math.log2(1000);
      const f = 20 * 2 ** oct;
      const body = -34 - 6 * Math.abs(Math.log2(f / 400));
      const pres = -40 + 10 * Math.exp(-((Math.log2(f / 3000)) ** 2));
      return Math.max(body, pres) + 3 * Math.sin(t * 5 + k * 0.7) - (f < 80 ? 20 : 0);
    });
    sections.push(["rta", 120, bands]);
  }
  const parts = [];
  const head = Buffer.alloc(16);
  head.write("CMTR", 0, "latin1");
  head.writeUInt8(1, 4);
  head.writeUInt8(sections.length, 5);
  head.writeBigUInt64LE(BigInt(seq), 8);
  parts.push(head);
  for (const [name, cols, values] of sections) {
    const h = Buffer.alloc(1 + name.length + 3);
    h.writeUInt8(name.length, 0);
    h.write(name, 1, "latin1");
    h.writeUInt16LE(values.length / cols, 1 + name.length);
    h.writeUInt8(cols, 3 + name.length);
    const v = Buffer.alloc(values.length * 2);
    const top = name === "late" || name === "bus_late" ? 32767 : 1000; // counts: whole numbers modulo 3000
    values.forEach((x, i) => v.writeInt16LE(x === null ? -1440 : Math.max(-1440, Math.min(top, Math.round(x * 10))), i * 2));
    parts.push(h, v);
  }
  return Buffer.concat(parts);
}
