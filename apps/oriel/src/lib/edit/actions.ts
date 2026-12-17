// Actions — a slide's (the Edit view) and a macro's (the Show page's Macros tab) use the same
// editor (ActionList): one-line summaries, new actions of each kind, the Add Action menu (the
// kinds in ProPresenter's order, each with a submenu of what it acts on) and the Action
// Palette (every leaf of that menu, searchable), and the edit ops that add, remove, move and
// change a slide's actions (each a single undo step).

import type { ActionKind, CaptureOperation, ClearLayer, CommProtocol, PresentationOp, SlideAction, SlideTarget, TimerOperation } from "$protocol";
import type { MenuItem } from "../shell/menu";
import { formatDuration } from "../pages/timers/timers";


export const KIND_LABELS: Record<ActionKind["type"], string> = {
  media: "Media",
  videoInput: "Video Input",
  audioInput: "Audio Input",
  clearLayer: "Clear Layer",
  clearGroup: "Clear Group",
  timer: "Timer",
  message: "Message",
  prop: "Prop",
  look: "Look",
  stageLayout: "Stage Theme",
  macro: "Macro",
  trigger: "Trigger",
  slideDestination: "Slide Destination",
  mediaPlaylist: "Media Playlist",
  audioPlaylist: "Audio Playlist",
  communication: "Communication",
  capture: "Capture",
  cantorTrack: "Start Track",
  unsupported: "Unsupported",
  unknown: "Unknown",
};

/** Layers a Clear Layer action can target, in menu order. */
export const CLEAR_TARGETS: { layer: ClearLayer; label: string }[] = [
  { layer: "all", label: "All" },
  { layer: "slide", label: "Slide" },
  { layer: "media", label: "Media" },
  { layer: "videoInput", label: "Video Input" },
  { layer: "announcements", label: "Announcements" },
  { layer: "props", label: "Props" },
  { layer: "messages", label: "Messages" },
  { layer: "audio", label: "Audio" },
];

/** Names of the documents actions point at (a missing one shows the link's own name hint). */
export interface ActionNames {
  timers?: Map<string, string>;
  messages?: Map<string, string>;
  props?: Map<string, string>;
  looks?: Map<string, string>;
  clearGroups?: Map<string, string>;
  stageLayouts?: Map<string, string>;
  macros?: Map<string, string>;
  mediaBins?: Map<string, string>;
  audioPlaylists?: Map<string, string>;
  videoInputs?: Map<string, string>;
  audioInputs?: Map<string, string>;
  streamTargets?: Map<string, string>;
  /** Cantor | Live's backing tracks, by folder. */
  cantorTracks?: Map<string, string>;
}

function named(map: Map<string, string> | undefined, link: { id: string; name?: string }): string {
  return map?.get(link.id) ?? (link.name ? `${link.name} (missing)` : "(missing)");
}

export function timerOpLabel(op: TimerOperation | undefined): string {
  const o = op ?? { type: "start" };
  switch (o.type) {
    case "start":
      return "Start";
    case "stop":
      return "Stop";
    case "reset":
      return "Reset";
    case "restart":
      return "Reset and start";
    case "set":
      return `Set to ${formatDuration(o.seconds)}`;
    case "adjust":
      return `${o.seconds < 0 ? "Subtract" : "Add"} ${formatDuration(Math.abs(o.seconds))}`;
    default:
      return "Unknown operation";
  }
}

/** One line describing what an action does. */
export function actionSummary(a: SlideAction, names: ActionNames = {}): string {
  const k = a.kind;
  switch (k.type) {
    case "media":
      return `${a.name ?? "Media"} (${k.layer ?? "background"})`;
    case "timer":
      return `${timerOpLabel(k.operation)}: ${named(names.timers, k.timer)}`;
    case "message":
      return `${k.show === false ? "Hide" : "Show"}: ${named(names.messages, k.message)}`;
    case "prop":
      return `${k.show === false ? "Hide" : "Show"}: ${named(names.props, k.prop)}`;
    case "look":
      return named(names.looks, k.look);
    case "clearLayer": {
      const t = (k.targets ?? []).map((x) => CLEAR_TARGETS.find((c) => c.layer === (x.layer ?? "all"))?.label ?? x.layer ?? "All");
      return t.length ? t.join(", ") : "Nothing";
    }
    case "clearGroup":
      return named(names.clearGroups, k.group);
    case "stageLayout": {
      const n = k.assignments?.length ?? 0;
      return n ? k.assignments!.map((x) => (names.stageLayouts ? named(names.stageLayouts, x.layout) : (x.layout.name ?? x.layout.id.slice(0, 8)))).join(", ") : "No stage theme";
    }
    case "macro":
      return names.macros ? named(names.macros, k.target) : (k.target.name ?? k.target.id.slice(0, 8));
    case "videoInput":
      return names.videoInputs ? named(names.videoInputs, k.input) : (a.name ?? k.input.name ?? "Video input");
    case "audioInput":
      return `${audioInputOpLabel(k.on, k.levelDb)}: ${names.audioInputs ? named(names.audioInputs, k.input) : (k.input.name ?? "Audio input")}`;
    case "slideDestination":
      return destinationLabel(k.target);
    case "mediaPlaylist":
      return `${names.mediaBins ? named(names.mediaBins, k.bin) : (k.bin.name ?? "Media playlist")}${k.item ? "" : " (first item)"}`;
    case "audioPlaylist":
      return `${names.audioPlaylists ? named(names.audioPlaylists, k.playlist) : (k.playlist.name ?? "Audio playlist")}${k.item ? "" : " (from the start)"}`;
    case "communication": {
      const proto = protocolLabel(k.protocol);
      const a = k.address?.trim() ?? "";
      if (k.protocol === "http") return `${k.method ?? "GET"} ${a ? shownHttp(a) : "no address"}`;
      if (unfinished(a)) return `${proto} no address`;
      return `${proto} ${unknownUrl(k.protocol, a) ? shownHttp(a) : shownSocket(a)}`;
    }
    case "capture":
      return captureLabel(k.operation, names.streamTargets);
    case "cantorTrack": {
      const t = k.track?.trim() ?? "";
      if (!t) return "No track";
      const name = names.cantorTracks ? (names.cantorTracks.get(t) ?? `${t} (missing)`) : t;
      return `${name}${k.countIn === false ? " (no count-in)" : ""}`;
    }
    case "trigger":
      return k.target.type === "presentation" ? (k.target.presentation.name ?? "Presentation") : "Playlist item";
    case "unsupported":
      return `${k.sourceType} (not supported)`;
    default:
      return "Unknown action (from a newer version)";
  }
}

/** The longest action delay, seconds (the server refuses longer ones). */
export const MAX_DELAY = 3600;

/** An action with a new delay (seconds after its slide is triggered or its macro runs):
 *  clamped into 0–3600 s, to the millisecond; 0 (or not a number) leaves it out. */
export function withDelay(a: SlideAction, seconds: number): SlideAction {
  const rest = { ...a };
  delete rest.delay;
  const s = Number.isFinite(seconds) ? Math.min(MAX_DELAY, Math.max(0, Math.round(seconds * 1000) / 1000)) : 0;
  return s > 0 ? { ...rest, delay: s } : rest;
}

/** The delay badge's text ("0.5 s", "12 s", "1:30", "2:05.5"), or null for an action that
 *  runs at once. */
export function delayLabel(seconds: number | undefined): string | null {
  if (seconds === undefined || !Number.isFinite(seconds) || seconds <= 0) return null;
  const s = Math.round(seconds * 100) / 100;
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  const rest = Math.round((s - m * 60) * 100) / 100;
  return `${m}:${rest < 10 ? "0" : ""}${rest}`;
}

/** Kinds this app edits (the rest are listed read-only: media cues, imported kinds). */
export function isEditable(a: SlideAction): boolean {
  return !["media", "trigger", "unsupported", "unknown"].includes(a.kind.type);
}

/** What an audio input action does ("On at −6 dB", "Off", "Level −12 dB"). */
export function audioInputOpLabel(on: boolean | undefined, levelDb: number | undefined): string {
  const lvl = levelDb === undefined ? "" : `${Math.round(levelDb * 10) / 10} dB`.replace("-", "−");
  if (on === true) return lvl ? `On at ${lvl}` : "On";
  if (on === false) return lvl ? `Off (level ${lvl})` : "Off";
  return lvl ? `Level ${lvl}` : "Nothing";
}

export function destinationLabel(t: SlideTarget | undefined): string {
  return t === "stageOnly" ? "Stage only" : "Audience and stage";
}

export function protocolLabel(p: CommProtocol | undefined): string {
  return p === "udp" ? "UDP" : p === "http" ? "HTTP" : p === "unknown" ? "Unknown" : "TCP";
}

/** Capture operations, in menu order. */
export const CAPTURE_OPS: { type: CaptureOperation["type"]; label: string; stream?: boolean }[] = [
  { type: "startRecording", label: "Start recording" },
  { type: "stopRecording", label: "Stop recording" },
  { type: "startStream", label: "Start streaming", stream: true },
  { type: "stopStream", label: "Stop streaming", stream: true },
  { type: "stopAll", label: "Stop recording and streaming" },
];

export function captureLabel(op: CaptureOperation | undefined, targets?: Map<string, string>): string {
  const o = op ?? { type: "unknown" };
  const base = CAPTURE_OPS.find((c) => c.type === o.type)?.label ?? "Unknown operation";
  if (o.type === "startStream" || o.type === "stopStream") {
    if (!o.target) return `${base}: every target`;
    return `${base}: ${targets?.get(o.target) ?? o.target}`;
  }
  return base;
}

const AMBIGUOUS = "Write a user name or password holding / ? # @ or \\ with % escapes (%2F, %3F, %23, %40, %5C)";
const BAD_PORT = "The port is a number from 0 to 65535";
const BRACKETS = "An IPv6 address is written [address] or [address]:port";

/** An HTTP address's authority read as the server reads it (`own_address::authority`): it
 *  ends at the first `/`, `?`, `#` or `\`; its host and port follow its last `@`; an empty port
 *  (`host:`) is none. `problem` when it can't be read one way (a `\` there; a port that isn't a
 *  number with an `@` after it: a password holding `/`, `?` or `#` unescaped) or the port isn't
 *  a number from 0 to 65535. */
function httpAuthority(address: string): { scheme: string; shown: string; problem: string | null } {
  const a = address.trim();
  const m = /^([a-z][a-z0-9+.-]*):\/\/(.*)$/is.exec(a);
  const scheme = m ? m[1]!.toLowerCase() : "http";
  const rest = m ? m[2]! : a;
  const end = rest.search(/[/?#\\]/);
  const after = end < 0 ? "" : rest.slice(end);
  const fail = (problem: string) => ({ scheme, shown: "", problem });
  if (after.startsWith("\\")) return fail(AMBIGUOUS);
  const auth = end < 0 ? rest : rest.slice(0, end);
  const hostPort = auth.slice(auth.lastIndexOf("@") + 1).trim();
  let host: string;
  let port: string | undefined;
  if (hostPort.startsWith("[")) {
    const close = hostPort.indexOf("]");
    if (close < 0) return fail(BRACKETS);
    host = hostPort.slice(1, close);
    const tail = hostPort.slice(close + 1);
    if (tail && !tail.startsWith(":")) return fail(BRACKETS);
    port = tail ? tail.slice(1) : undefined;
  } else if ((hostPort.match(/:/g) ?? []).length > 1) {
    host = hostPort; // a bare IPv6 address, no port
  } else {
    const i = hostPort.indexOf(":");
    host = i < 0 ? hostPort : hostPort.slice(0, i);
    port = i < 0 ? undefined : hostPort.slice(i + 1);
  }
  if (port && !(/^\d+$/.test(port) && Number(port) <= 65535)) return fail(after.includes("@") ? AMBIGUOUS : BAD_PORT);
  if (/[\s@[\]\\/?#]/.test(host)) return fail(AMBIGUOUS);
  const h = host.includes(":") ? `[${host}]` : host;
  return { scheme, shown: port ? `${h}:${Number(port)}` : h, problem: null };
}

/** An HTTP address as summaries show it: `scheme://host:port` only, never a user, password,
 *  path or query (they may hold a device's secrets), as the server shows it. One that can't be
 *  read (see `httpAuthority`) shows no address. */
export function shownHttp(address: string): string {
  const r = httpAuthority(address);
  return r.problem ? `${r.scheme}://(address not shown)` : `${r.scheme}://${r.shown}`;
}

/** A TCP / UDP address as summaries show it (the server's `communication::shown`): `host:port`
 *  as {@link socketHost} reads it (an IPv6 host in brackets), or no address at all when it
 *  can't be read (it may be a URL with a password, or a password typed there). */
export function shownSocket(address: string): string {
  const r = socketHost(address);
  if ("problem" in r) return "(address not shown)";
  return r.host.includes(":") ? `[${r.host}]:${r.port}` : `${r.host}:${r.port}`;
}

const NOT_HOST_PORT = "A TCP or UDP address is host:port (an IPv6 one [address]:port)";
const NOT_A_URL = "A TCP or UDP address is host:port, not a URL";
const NO_HOST = "The address has no host";

/** A port as the server reads it (Rust's `u16`: digits, a `+` allowed). */
const readPort = (p: string): number | null => (/^\+?\d+$/.test(p) && Number(p) <= 65535 ? Number(p) : null);

/** An IPv4 address as Rust's `Ipv4Addr` parser reads one: four numbers 0 to 255, no
 *  leading zeros. */
function isIpv4(s: string): boolean {
  const parts = s.split(".");
  return parts.length === 4 && parts.every((p) => /^(0|[1-9]\d{0,2})$/.test(p) && Number(p) <= 255);
}

/** An IPv6 address as Rust's `Ipv6Addr` parser reads one (no zone): eight groups of one to
 *  four hex digits, one `::` standing for at least one group, the last two groups maybe
 *  written as an IPv4 address. */
export function isIpv6(s: string): boolean {
  const halves = s.split("::");
  if (halves.length > 2) return false;
  const groups = (side: string, last: boolean): number | null => {
    if (!side) return 0;
    const parts = side.split(":");
    let n = 0;
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i]!;
      if (/^[0-9a-fA-F]{1,4}$/.test(p)) n += 1;
      else if (last && i === parts.length - 1 && isIpv4(p)) n += 2;
      else return null;
    }
    return n;
  };
  if (halves.length === 1) return groups(s, true) === 8;
  const head = groups(halves[0]!, false);
  const tail = groups(halves[1]!, true);
  return head !== null && tail !== null && head + tail <= 7;
}

/** An IPv6 address (one {@link isIpv6} takes) as the server writes it (Rust's `Ipv6Addr`
 *  display): lower-case hex without leading zeros, the longest run of two or more zero groups
 *  (the first of equal runs) as `::`, an IPv4-mapped address as `::ffff:a.b.c.d`; every other
 *  address in hex groups only (`::c000:201`, not `::192.0.2.1`). */
export function formatIpv6(s: string): string {
  const groups = (side: string): number[] =>
    side
      ? side.split(":").flatMap((p) => {
          if (!isIpv4(p)) return [parseInt(p, 16)];
          const [a, b, c, d] = p.split(".").map(Number) as [number, number, number, number];
          return [a * 256 + b, c * 256 + d];
        })
      : [];
  const halves = s.split("::");
  const head = groups(halves[0]!);
  const tail = halves.length > 1 ? groups(halves[1]!) : [];
  const g = halves.length > 1 ? [...head, ...new Array<number>(8 - head.length - tail.length).fill(0), ...tail] : head;
  if (g.slice(0, 5).every((x) => x === 0) && g[5] === 0xffff) {
    return `::ffff:${g[6]! >> 8}.${g[6]! & 255}.${g[7]! >> 8}.${g[7]! & 255}`;
  }
  let best = { start: 0, len: 0 };
  let run = { start: 0, len: 0 };
  g.forEach((x, i) => {
    if (x !== 0) {
      run = { start: 0, len: 0 };
      return;
    }
    if (run.len === 0) run.start = i;
    run.len += 1;
    if (run.len > best.len) best = { ...run };
  });
  const hex = (xs: number[]) => xs.map((x) => x.toString(16)).join(":");
  return best.len > 1 ? `${hex(g.slice(0, best.start))}::${hex(g.slice(best.start + best.len))}` : hex(g);
}

/** A host that holds ':' is an IPv6 address (a `%zone` after it allowed), as the server
 *  reads it; `admin:secret` is no host. */
const ipv6Host = (host: string): boolean => isIpv6(host.split("%")[0]!);

/** A TCP / UDP address read as the server reads it (`communication::socket_host`, the way the
 *  system's name lookup reads it): `ip:port` or `[v6]:port` as an address (Rust's `SocketAddr`:
 *  a real IPv6 address, a numeric zone, a port of digits only; the host as the server writes
 *  it, {@link formatIpv6}, without the zone); else the host is what comes
 *  before the last `:`, the port a number from 0 to 65535. No host, no port, a URL, a host
 *  holding a space, `[`, `]`, `@`, `/`, `\`, `?` or `#`, or a host holding ':' that isn't an
 *  IPv6 address is refused (the same messages). */
export function socketHost(address: string): { host: string; port: number } | { problem: string } {
  const a = address.trim();
  const v6 = /^\[([^\]%]*)(?:%(\d+))?\]:(\d+)$/.exec(a);
  if (v6 && isIpv6(v6[1]!) && (v6[2] === undefined || Number(v6[2]) <= 0xffffffff) && Number(v6[3]) <= 65535) {
    return { host: formatIpv6(v6[1]!), port: Number(v6[3]) };
  }
  if (a.includes("://")) return { problem: NOT_A_URL };
  const i = a.lastIndexOf(":");
  if (i < 0) return { problem: NOT_HOST_PORT };
  const host = a.slice(0, i);
  const port = readPort(a.slice(i + 1));
  if (port === null) return { problem: BAD_PORT };
  if (!host) return { problem: NO_HOST };
  if (/[\s[\]@/\\?#]/.test(host)) return { problem: NOT_HOST_PORT };
  if (host.includes(":") && !ipv6Host(host)) return { problem: NOT_HOST_PORT };
  return { host, port };
}

/** An address of a newer version's protocol read as a URL, as the server reads it
 *  (`communication::shown`): one holding `://`. */
const unknownUrl = (protocol: CommProtocol | undefined, address: string): boolean => protocol === "unknown" && address.includes("://");

/** An address not filled in yet (the server skips the action, `communication::unfinished`):
 *  empty, or a scheme without a host (`http://`). */
function unfinished(address: string): boolean {
  const a = address.trim();
  return !a || /^[a-z][a-z0-9+.-]*:\/\/\s*$/i.test(a);
}

/** A bare `host:port` (or `[v6]:port`), or a URL for HTTP: the address field's check (null =
 *  fine). */
export function addressProblem(protocol: CommProtocol | undefined, address: string): string | null {
  const a = address.trim();
  if (protocol === "http") {
    // The server refuses another scheme even without a host (`ws://`).
    if (!a || /^https?:\/\/\s*$/i.test(a)) return "Enter the device's address";
    if (!/^https?:\/\/[^\s/]+/i.test(a)) return "An http:// or https:// address";
    return httpAuthority(a).problem;
  }
  if (unfinished(a)) return "Enter the device's address";
  if (unknownUrl(protocol, a)) return httpAuthority(a).problem;
  const r = socketHost(a);
  return "problem" in r ? r.problem : null;
}

/** The address an action keeps when its protocol changes from `from` to `to`, so a URL never
 *  goes to TCP or UDP (nor `host:port` to HTTP): TCP ↔ UDP keep it; to HTTP, `host:port`
 *  becomes `http://host:port` (else `http://`, to fill in); to TCP or UDP, a URL's host and
 *  port become `host:port` (no user, password or path), else it is cleared. A newer version's
 *  protocol's address holding `://` is a URL (as the server reads it); to HTTP, one whose
 *  scheme isn't http or https becomes `http://host:port` (no user, password or path), else
 *  `http://`. */
export function addressFor(address: string, from: CommProtocol | undefined, to: CommProtocol): string {
  const a = address.trim();
  const http = (p: CommProtocol | undefined) => p === "http" || unknownUrl(p, a);
  if (http(from) === http(to)) {
    if (to !== "http" || !a || /^https?:\/\//i.test(a)) return a;
    const r = httpAuthority(a);
    return r.problem || !r.shown ? "http://" : `http://${r.shown}`;
  }
  if (http(to)) {
    const r = unfinished(a) ? null : socketHost(a);
    if (!r || "problem" in r) return "http://";
    return `http://${r.host.includes(":") ? `[${r.host}]` : r.host}:${r.port}`;
  }
  if (unfinished(a)) return "";
  const r = httpAuthority(a);
  if (r.problem || !r.shown) return "";
  const hp = socketHost(r.shown);
  return "problem" in hp ? "" : r.shown;
}

// ---- ops ---------------------------------------------------------------------------------

export function addActionOp(slide: string, actions: SlideAction[], action: SlideAction): PresentationOp {
  const last = actions[actions.length - 1];
  return { type: "addSlideAction", slide, action, ...(last ? { after: last.id } : {}) };
}

export function removeActionOp(slide: string, action: string): PresentationOp {
  return { type: "removeSlideAction", slide, action };
}

export function setActionOp(slide: string, action: SlideAction): PresentationOp {
  return { type: "setSlideAction", slide, action };
}

/** Moves the action at `index` by `delta` places (null when it cannot move). */
export function moveActionOp(slide: string, actions: SlideAction[], index: number, delta: -1 | 1): PresentationOp | null {
  const to = index + delta;
  if (index < 0 || index >= actions.length || to < 0 || to >= actions.length) return null;
  const rest = actions.filter((_, i) => i !== index);
  const after = to === 0 ? undefined : rest[to - 1]!.id;
  return { type: "moveSlideAction", slide, action: actions[index]!.id, ...(after ? { after } : {}) };
}

/** Moves an action so it ends at position `to` (drag and drop); null when nothing moves. */
export function moveActionTo(slide: string, actions: SlideAction[], from: number, to: number): PresentationOp | null {
  if (from === to || from < 0 || from >= actions.length) return null;
  const rest = actions.filter((_, i) => i !== from);
  const at = Math.max(0, Math.min(to, rest.length));
  const after = at === 0 ? undefined : rest[at - 1]!.id;
  return { type: "moveSlideAction", slide, action: actions[from]!.id, ...(after ? { after } : {}) };
}

// ---- the Add Action menu and the Action Palette ------------------------------------------------

/** What actions can act on (each list in its own order). */
export interface Choice {
  id: string;
  name?: string;
}
export interface ActionChoices {
  timers: Choice[];
  messages: Choice[];
  props: Choice[];
  looks: Choice[];
  clearGroups: Choice[];
  stageLayouts: Choice[];
  macros: Choice[];
  mediaBins: Choice[];
  audioPlaylists: Choice[];
  videoInputs: Choice[];
  audioInputs: Choice[];
  streamTargets: Choice[];
  /** Cantor | Live's backing tracks (`id`: the track's folder). */
  cantorTracks: Choice[];
}

export const NO_CHOICES: ActionChoices = { timers: [], messages: [], props: [], looks: [], clearGroups: [], stageLayouts: [], macros: [], mediaBins: [], audioPlaylists: [], videoInputs: [], audioInputs: [], streamTargets: [], cantorTracks: [] };

const linkTo = (c: Choice) => ({ id: c.id, ...(c.name ? { name: c.name } : {}) });

/** The Add Action menu: ProPresenter's kinds in its order, each a submenu of what it acts on
 *  (`add` gets the new kind and a name for it). A kind with nothing to act on is greyed with
 *  why. `self`: the macro being edited (left out of the Macro submenu). */
export function actionMenu(c: ActionChoices, add: (kind: ActionKind) => void, self?: string): MenuItem[] {
  let n = 0;
  const leaf = (label: string, kind: ActionKind, extra: Partial<Extract<MenuItem, { type: "item" }>> = {}): MenuItem => ({ type: "item", id: `a${n++}`, label, run: () => add(kind), ...extra });
  const named = (list: Choice[], fallback: string) => list.map((x) => ({ x, label: x.name || fallback }));
  const sub = (id: string, label: string, items: MenuItem[], empty: string): MenuItem =>
    items.length ? { type: "item", id, label, submenu: items } : { type: "item", id, label, disabled: true, title: empty };
  const timerOps: { label: string; op: TimerOperation }[] = [
    { label: "Start", op: { type: "start" } },
    { label: "Stop", op: { type: "stop" } },
    { label: "Reset", op: { type: "reset" } },
    { label: "Reset and start", op: { type: "restart" } },
  ];
  const clearItems: MenuItem[] = [
    ...CLEAR_TARGETS.map((t) => leaf(t.label, { type: "clearLayer", targets: [t.layer === "all" ? {} : { layer: t.layer }] })),
    ...(c.clearGroups.length ? [{ type: "separator" } as MenuItem, { type: "header", label: "Clear groups" } as MenuItem] : []),
    ...named(c.clearGroups, "Clear group").map(({ x, label }) => leaf(label, { type: "clearGroup", group: linkTo(x) })),
  ];
  const macros = c.macros.filter((m) => m.id !== self);
  return [
    sub("clear", "Clear", clearItems, ""),
    sub("look", "Audience Look", named(c.looks, "Look").map(({ x, label }) => leaf(label, { type: "look", look: linkTo(x) })), "There are no looks"),
    sub("stage", "Stage Theme", named(c.stageLayouts, "Stage theme").map(({ x, label }) => leaf(label, { type: "stageLayout", assignments: [{ layout: linkTo(x) }] })), "There are no stage themes"),
    sub("destination", "Slide Destination", [leaf("Audience and stage", { type: "slideDestination" }), leaf("Stage only", { type: "slideDestination", target: "stageOnly" })], ""),
    sub(
      "timer",
      "Timer",
      named(c.timers, "Timer").map(({ x, label }) => ({ type: "item", id: `t-${x.id}`, label, submenu: timerOps.map((o) => leaf(o.label, { type: "timer", timer: linkTo(x), operation: o.op })) }) as MenuItem),
      "There are no timers",
    ),
    sub(
      "props",
      "Props",
      named(c.props, "Prop").map(({ x, label }) => ({ type: "item", id: `p-${x.id}`, label, submenu: [leaf("Show", { type: "prop", prop: linkTo(x) }), leaf("Hide", { type: "prop", prop: linkTo(x), show: false })] }) as MenuItem),
      "There are no props",
    ),
    sub(
      "message",
      "Message",
      named(c.messages, "Message").map(({ x, label }) => ({ type: "item", id: `m-${x.id}`, label, submenu: [leaf("Show", { type: "message", message: linkTo(x) }), leaf("Hide", { type: "message", message: linkTo(x), show: false })] }) as MenuItem),
      "There are no messages",
    ),
    sub("mediaPlaylist", "Media Playlist", named(c.mediaBins, "Media playlist").map(({ x, label }) => leaf(label, { type: "mediaPlaylist", bin: linkTo(x) })), "There are no media playlists"),
    sub("audioPlaylist", "Audio Playlist", named(c.audioPlaylists, "Audio playlist").map(({ x, label }) => leaf(label, { type: "audioPlaylist", playlist: linkTo(x) })), "There are no audio playlists"),
    sub(
      "communication",
      "Communication",
      [
        leaf("TCP message…", { type: "communication", protocol: "tcp", address: "", message: "" }),
        leaf("UDP message…", { type: "communication", protocol: "udp", address: "", message: "" }),
        leaf("HTTP request…", { type: "communication", protocol: "http", address: "http://", message: "" }),
      ],
      "",
    ),
    sub(
      "audioInput",
      "Audio Input",
      named(c.audioInputs, "Audio input").map(
        ({ x, label }) =>
          ({
            type: "item",
            id: `ai-${x.id}`,
            label,
            submenu: [leaf("On", { type: "audioInput", input: linkTo(x), on: true }), leaf("Off", { type: "audioInput", input: linkTo(x), on: false }), leaf("Set level…", { type: "audioInput", input: linkTo(x), levelDb: 0 })],
          }) as MenuItem,
      ),
      "There are no audio inputs (add them in Settings ▸ Audio)",
    ),
    sub("videoInput", "Video Input", named(c.videoInputs, "Video input").map(({ x, label }) => leaf(label, { type: "videoInput", input: linkTo(x) })), "There are no video inputs"),
    sub("macro", "Macro", named(macros, "Macro").map(({ x, label }) => leaf(label, { type: "macro", target: linkTo(x) })), "There are no other macros"),
    sub(
      "capture",
      "Capture",
      CAPTURE_OPS.flatMap((o): MenuItem[] =>
        o.stream
          ? c.streamTargets.length
            ? [{ type: "item", id: `c-${o.type}`, label: o.label, submenu: [leaf("Every target", { type: "capture", operation: { type: o.type } as CaptureOperation }), ...named(c.streamTargets, "Target").map(({ x, label }) => leaf(label, { type: "capture", operation: { type: o.type, target: x.id } as CaptureOperation }))] }]
            : [leaf(o.label, { type: "capture", operation: { type: o.type } as CaptureOperation })]
          : [leaf(o.label, { type: "capture", operation: { type: o.type } as CaptureOperation })],
      ),
      "",
    ),
    sub(
      "cantorTrack",
      "Start Track",
      named(c.cantorTracks, "Track").map(({ x, label }) => leaf(label, { type: "cantorTrack", track: x.id })),
      "There are no backing tracks (add them in Cantor | Live ▸ Tracks)",
    ),
  ];
}

/** One Action Palette entry: a menu leaf with its path ("Timer ▸ Walk-in ▸ Start"). */
export interface PaletteEntry {
  label: string;
  disabled?: boolean;
  title?: string;
  run?: () => void;
}

/** Every leaf of a menu, with its path (greyed kinds too, so the palette says why). */
export function flattenMenu(items: MenuItem[], path: string[] = []): PaletteEntry[] {
  return items.flatMap((it): PaletteEntry[] => {
    if (it.type !== "item") return [];
    const p = [...path, it.label];
    if (it.submenu) return flattenMenu(it.submenu, p);
    return [{ label: p.join(" ▸ "), disabled: it.disabled, title: it.title, run: it.run }];
  });
}

/** The entries matching a search: every word must appear in the path (any order, ignoring
 *  case); enabled ones first, then by path. */
export function searchPalette(entries: PaletteEntry[], q: string): PaletteEntry[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const hit = entries.filter((e) => words.every((w) => e.label.toLowerCase().includes(w)));
  return hit.sort((a, b) => Number(!!a.disabled) - Number(!!b.disabled));
}

/** A new action of a kind with a fresh ID. */
export function makeAction(id: string, kind: ActionKind): SlideAction {
  return { id, kind };
}
