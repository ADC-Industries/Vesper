// The musicians' mix page in the stub (server.mjs serves `/mix/` from the build and hands its
// socket, `/api/v1/phones/packs`, here; protocol README, "In-ear packs"): one tablet with two
// packs, its changes kept and answered as the desk does, meters that move. Synthetic names.
//
// `packsControl` (`POST /api/v1/__stub/packs`): {reset: true}, {given: false} (no pack),
// {running: false} (the desk is off), {desk: PackAsk} (somebody else's change),
// {names: {pack?, channels?: {n: name}}} (the first pack's names changed at the desk),
// {line: "on"|"down"|"ended"|"noDesk"} (down: every connection cut and refused).

const TICK_MS = 100;
const OFF = -144;
const NAMES = ["Kick", "Snare", "Overheads", "Bass", "Electric guitar", "Acoustic guitar", "Keys", "Lead vocal", "Backing vocals", "Pulpit", "Tracks", "Click"];
const LEVELS = [-3.6, -10, -16.4, 2, -14.8, -13.2, -14, -5.2, -15.6, -10.8, -12.4, -8];
/** Each channel's peak as it sounds, dBFS (null: silent). */
const PEAKS = [-12, -14, -20, -16, -18, -20, -18, -14, -20, null, -16, -12];

export const PACK_CODE = "7KQ4M-X9PRT";
const CREDENTIAL = "vph1.stub.tablet";

const mixOf = (bus, name, stereo) => ({
  bus,
  name,
  stereo,
  level: -2,
  mute: false,
  // (Tracks is a linked pair: channels 11 and 12.)
  channels: NAMES.map((n, i) => ({ n: i < 11 ? i + 1 : 13, name: n, on: n !== "Snare", level: LEVELS[i], ...(stereo && n !== "Tracks" ? { pan: n === "Electric guitar" ? 0.6 : 0 } : {}) })),
});

let desk;
function reset() {
  desk = { given: true, running: true, line: "on", mixes: [mixOf(3, "In-ear pack 3", true), mixOf(5, "Keys pack", false)] };
}
reset();
const peers = new Set();

function stateOf(p) {
  const packs = desk.running && desk.given ? desk.mixes.map(({ bus, name }) => ({ bus, name })) : [];
  return { type: "state", name: "Bass tablet", running: desk.running, packs, mix: packs.length ? (desk.mixes.find((m) => m.bus === p.bus) ?? desk.mixes[0]) : null, done: p.done };
}
const tell = () => {
  for (const p of peers) p.peer.send(stateOf(p));
};

/** Does `ask`; why not, if it can't. */
function doAsk(ask) {
  const mix = desk.given && desk.mixes.find((m) => m.bus === ask.bus);
  if (!mix) return "that isn't one of this device's in-ear packs";
  if (ask.level !== undefined) mix.level = ask.level;
  if (ask.mute !== undefined) mix.mute = ask.mute;
  for (const { n, ...c } of ask.channels ?? []) Object.assign(mix.channels.find((x) => x.n === n) ?? {}, c);
  return null;
}

const close = (peer) => (desk.line === "ended" ? peer.closeWith(4003, "no longer allowed") : desk.line === "noDesk" ? peer.closeWith(4004, "the sound desk isn't running") : peer.drop());

/** A page's socket opened with `token`. */
export function packsOpened(peer, token) {
  if (desk.line !== "on") return close(peer);
  if (token !== CREDENTIAL) return peer.closeWith(4003, "no longer allowed");
  const p = { peer, bus: null, done: 0, t: 0 };
  peers.add(p);
  peer.send(stateOf(p));
  p.timer = setInterval(() => {
    if (!peer.open) return packsClosed(peer);
    const { mix } = stateOf(p);
    p.t += 1;
    if (!mix) return p.t % 10 === 0 && peer.send(stateOf(p));
    // (Steady to the eye in a picture: a few dB up and down.)
    const at = (i) => 2 * Math.sin(p.t / 3 + i);
    const channels = mix.channels.map((c, i) => (c.on && c.level > OFF && PEAKS[i] !== null ? PEAKS[i] + c.level + at(i) : null));
    peer.send({ type: "meters", bus: mix.bus, level: mix.mute ? null : -18 + mix.level + at(20), channels });
  }, TICK_MS);
}

export function packsClosed(peer) {
  for (const p of peers) {
    if (p.peer !== peer) continue;
    clearInterval(p.timer);
    peers.delete(p);
  }
}

export function packsHeard(peer, text) {
  const p = [...peers].find((x) => x.peer === peer);
  if (!p) return;
  const ask = JSON.parse(text);
  const why = doAsk(ask);
  if (why) peer.send({ type: "refused", message: why });
  else p.bus = ask.bus;
  p.done = Math.max(p.done, ask.seq ?? 0);
  tell();
}

/** `POST /phones/enrol`: the one code there is. */
export function packsEnrol(res, body, { json, apiError }) {
  if (String(body.code).toUpperCase().replace("-", "") !== PACK_CODE.replace("-", "")) return apiError(res, 403, "forbidden", "wrong or expired pairing code");
  return json(res, 200, { phoneId: "stub", name: "Bass tablet", kind: "browser", credential: CREDENTIAL });
}

export function packsControl(b) {
  if (b.reset) reset();
  if (b.given !== undefined) desk.given = b.given;
  if (b.running !== undefined) desk.running = b.running;
  if (b.desk) doAsk(b.desk);
  if (b.names) {
    const [mix] = desk.mixes;
    mix.name = b.names.pack ?? mix.name;
    for (const c of mix.channels) c.name = b.names.channels?.[c.n] ?? c.name;
  }
  if (b.line) desk.line = b.line;
  if (desk.line !== "on") {
    for (const { peer } of [...peers]) {
      packsClosed(peer);
      close(peer);
    }
  } else tell();
}
