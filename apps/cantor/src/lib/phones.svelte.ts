// This PC's headphones, the desk's headphone bus played here: as **IDN media** in the desktop
// app (the shell receives the desk's IDN source through this PC's IDN Node and plays it on the
// output chosen in Config: `phonesBackend.ts`, `src-tauri/src/phones.rs`), else, and whenever
// that doesn't work, as **web audio** over the headphones socket (`MonitorClient`, today's way).
//
// - IDN media: the headphones socket opened with `format=idn` sends no sound but where the bus
//   is (`CantorHeadphonesMessage`: the desk's source and its two channels, the solo); the shell
//   is told to play those (again when they change).
// - Falling back, by itself and for the rest of this listening (turning the phones off and on
//   tries IDN media again): the browser build or a server without the capability (from the
//   start); no IDN Node on this PC; the server says the bus isn't on the network; the shell's
//   receiver failed; no sound within `IDN_START_MS` of asking; the source lost for
//   `IDN_LOST_MS`; the socket closed.
// - One exception: the Node connection it failed on was replaced (`nodeRenewed`: the Vesper
//   Launcher restarted or updated, and its IDN Node has another name), which is no failure of
//   IDN audio. Looked at every `IDN_RECHECK_MS` while web audio plays; a new connection tries
//   IDN media again by itself. Not when there was no Node at the start.
// - `mode` ("idn" | "web") and `why` (for the status's tooltip) say which plays and why.

import type { CantorHeadphonesMessage } from "$protocol";
import { socketUrl } from "@vesper/client";
import type { PhonesBackend, PhonesStatus } from "./phonesBackend";

/** No sound this long after asking for IDN media and the headphones go to web audio, ms. */
export const IDN_START_MS = 5000;

/** The IDN source lost (or silent) this long and the headphones go to web audio, ms. */
export const IDN_LOST_MS = 3000;

/** How often, after falling back, the shell's Node connection is looked at again, ms. */
export const IDN_RECHECK_MS = 10_000;

/**
 * After IDN audio fell back on the Node connection `failedOn` (its generation; null: none
 * known), whether the shell's connection `now` replaced it: the Launcher restarted or its link
 * moved, so IDN media is tried again. Never without a known connection to compare with (no
 * Node at the start), and never on the same one: a real failure of IDN audio isn't retried
 * by itself (turning the headphones off and on does).
 */
export function nodeRenewed(failedOn: number | null, now: number | undefined): boolean {
  return failedOn !== null && now !== undefined && now !== failedOn;
}

/** What the headphones play through: IDN media or web audio. */
export type PhonesMode = "idn" | "web";

/** The web-audio player (`MonitorClient` from `@vesper/client`). */
export interface WebPhones {
  readonly on: boolean;
  readonly live: boolean;
  readonly solo: boolean;
  readonly volume: number;
  readonly problem: string | null;
  start(): void;
  stop(): void;
  dispose(): void;
  setVolume(v: number): void;
  resume(): void;
  /** Plays on the browser's output `id` ("" the default) from now on, where it can. */
  setOutput?(id: string): Promise<void>;
}

/** A socket as the client uses it (the browser's `WebSocket`). */
interface SocketLike {
  onopen: (() => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onclose: ((e: { code: number }) => void) | null;
  close(code?: number): void;
}

/** The headphones socket's URL asking for IDN media. */
export function idnSocketUrl(restUrl: string): string {
  const u = new URL(socketUrl(restUrl));
  u.searchParams.set("format", "idn");
  return u.toString();
}

/** A text message of the IDN socket, or null when it isn't one. */
export function readIdnMessage(data: unknown): CantorHeadphonesMessage | null {
  if (typeof data !== "string") return null;
  try {
    const m = JSON.parse(data) as Record<string, unknown>;
    const ch = m.channels;
    if (m.type === "idnSource" && typeof m.source === "string" && Array.isArray(ch) && ch.length === 2 && ch.every((c: unknown) => Number.isInteger(c) && (c as number) >= 0)) {
      return { type: "idnSource", source: m.source, channels: ch as number[], solo: m.solo === true, ...(typeof m.port === "number" ? { port: m.port } : {}) };
    }
    if (m.type === "unavailable") return { type: "unavailable", message: typeof m.message === "string" ? m.message : "not on the network" };
  } catch {
    /* not JSON */
  }
  return null;
}

/** The tooltip's words for a live IDN receiver. */
export function idnLiveWhy(s: PhonesStatus, node: string): string {
  const parts = [`The desk's headphone bus as IDN media through ${node}`];
  if (s.via) parts.push(`(${s.via})`);
  let text = parts.join(" ");
  if (s.delayMs) text += `; heard ${Math.round(s.delayMs)} ms after the desk`;
  if (s.missing) text += `; ${Math.max(1, Math.round(s.missing / 48))} ms of sound came too late so far`;
  return text + ".";
}

export interface HeadphonesOptions {
  /** The headphones socket's REST URL (with this window's session). */
  url: () => string;
  /** The web-audio player, used when IDN media isn't. */
  web: WebPhones;
  /** The shell's IDN media; null: web audio only (`webOnly` says why). */
  backend: PhonesBackend | null;
  webOnly: string;
  /** The output device chosen for IDN media ("" the default). */
  device: () => string;
  /** Makes the socket (tests). */
  socket?: (url: string) => SocketLike;
}

export class HeadphonesClient {
  /** Playing in the headphones (asked for). */
  on = $state(false);
  /** IDN media or web audio, while on. */
  mode = $state<PhonesMode | null>(null);
  /** Why this mode, for the status's tooltip. */
  why = $state("");
  private idnLive = $state(false);
  private idnSolo = $state(false);
  private idnProblem = $state<string | null>(null);
  private ws: SocketLike | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** The source and channels the shell plays now. */
  private playing = "";
  private nodeName = "this PC's IDN Node";
  /** Each start of IDN media: a late answer of an earlier one is ignored. */
  private run = 0;
  /** The shell's Node connection IDN media last used (its generation; null: none known). */
  private nodeGen: number | null = null;
  /** While web audio plays after a fallback: looks whether that connection was replaced. */
  private recheck: ReturnType<typeof setInterval> | null = null;

  constructor(private readonly o: HeadphonesOptions) {}

  get live(): boolean {
    return this.mode === "web" ? this.o.web.live : this.idnLive;
  }
  get solo(): boolean {
    return this.mode === "web" ? this.o.web.solo : this.idnSolo;
  }
  get volume(): number {
    return this.o.web.volume;
  }
  get problem(): string | null {
    return this.mode === "web" ? this.o.web.problem : this.idnProblem;
  }

  /** Starts playing (from a click). */
  start() {
    if (this.on) return;
    this.on = true;
    if (!this.o.backend) {
      this.useWeb(this.o.webOnly || "Web audio.");
      return;
    }
    // The web player's sound output is made now, in the click (a webview starts sound only
    // from a gesture), and left paused: a fallback later plays at once.
    this.o.web.start();
    this.o.web.stop();
    this.startIdn(this.o.backend);
  }

  stop() {
    this.on = false;
    this.stopRecheck();
    this.endIdn();
    this.o.web.stop();
    this.mode = null;
    this.why = "";
  }

  dispose() {
    this.stop();
    this.o.web.dispose();
  }

  setVolume(v: number) {
    this.o.web.setVolume(v);
    this.o.backend?.volume(this.o.web.volume);
  }

  /** Back on after the server closed the socket for the role (a sign-in). */
  resume() {
    if (this.mode === "web") this.o.web.resume();
  }

  /** The web-audio player's output from now on (a browser's device id; "" the default). */
  async setWebOutput(id: string): Promise<void> {
    await this.o.web.setOutput?.(id);
  }

  /** The IDN media's output device changed (Config): opened again there while it plays. */
  outputChanged() {
    if (this.mode !== "idn" || !this.playing || !this.o.backend) return;
    const [source, channels] = JSON.parse(this.playing) as [string, number[]];
    this.playing = "";
    this.play(this.o.backend, this.run, source, channels);
  }

  private startIdn(backend: PhonesBackend) {
    const run = ++this.run;
    this.mode = "idn";
    this.why = "Asking for the desk's headphone bus as IDN media…";
    this.idnLive = false;
    this.idnProblem = null;
    this.nodeGen = null;
    this.arm(IDN_START_MS, "No sound came as IDN media");
    backend.node().then(
      (n) => {
        if (run !== this.run) return;
        this.nodeGen = n.generation ?? null;
        this.nodeName = n.via === "launcher" ? "the Vesper Launcher's IDN Node" : "this machine's IDN Node";
        this.openSocket(backend, run);
      },
      (e: unknown) => {
        if (run === this.run) this.fallBack(`No IDN Node on this PC: ${String(e instanceof Error ? e.message : e)}`);
      },
    );
  }

  private openSocket(backend: PhonesBackend, run: number) {
    let ws: SocketLike;
    try {
      const url = idnSocketUrl(this.o.url());
      ws = this.o.socket ? this.o.socket(url) : (new WebSocket(url) as unknown as SocketLike);
    } catch (e) {
      this.fallBack(`The headphones socket didn't open: ${String(e)}`);
      return;
    }
    this.ws = ws;
    ws.onmessage = (e) => {
      if (this.ws !== ws || run !== this.run) return;
      const m = readIdnMessage(e.data);
      if (!m) return;
      if (m.type === "unavailable") {
        this.fallBack(`The headphone bus isn't on the network: ${m.message}`);
        return;
      }
      this.idnSolo = m.solo;
      this.play(backend, run, m.source, m.channels);
    };
    ws.onclose = () => {
      if (this.ws !== ws || run !== this.run) return;
      this.ws = null;
      if (this.on && this.mode === "idn") this.fallBack("The server's headphones socket closed");
    };
  }

  /** Has the shell play `channels` of `source` (nothing when it plays them already). */
  private play(backend: PhonesBackend, run: number, source: string, channels: number[]) {
    const key = JSON.stringify([source, channels]);
    if (key === this.playing) return;
    this.playing = key;
    this.idnLive = false;
    this.arm(IDN_START_MS, "No sound came as IDN media");
    backend
      .open(source, channels, this.o.device(), this.o.web.volume, (s) => {
        if (run === this.run) this.status(s);
      })
      .catch((e: unknown) => {
        if (run === this.run) this.fallBack(`The IDN receiver didn't start: ${String(e instanceof Error ? e.message : e)}`);
      });
  }

  private status(s: PhonesStatus) {
    if (this.mode !== "idn") return;
    switch (s.state) {
      case "live":
        this.idnLive = true;
        // The shell says so about once a second while sound comes: quiet that long, it stopped.
        this.arm(IDN_LOST_MS, "No IDN sound came", true);
        this.why = idnLiveWhy(s, this.nodeName);
        break;
      case "lost":
        // Lost again while reconnecting: the clock already running goes on.
        if (this.idnLive || !this.timer) this.arm(IDN_LOST_MS, `The IDN source was lost${s.message ? ` (${s.message})` : ""}`);
        this.idnLive = false;
        break;
      case "failed":
        this.fallBack(`The IDN receiver stopped: ${s.message ?? "no reason given"}`);
        break;
      default:
        break;
    }
  }

  /** Falls back to web audio after `ms` unless sound comes first (`playing`: even while it was
   *  live, unless the shell says so again meanwhile). */
  private arm(ms: number, why: string, playing = false) {
    this.disarm();
    this.timer = setTimeout(() => {
      this.timer = null;
      if (this.on && this.mode === "idn" && (playing || !this.idnLive)) this.fallBack(`${why} for ${Math.round(ms / 1000)} s`);
    }, ms);
  }

  private disarm() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
  }

  private endIdn() {
    this.run++;
    this.disarm();
    const ws = this.ws;
    this.ws = null;
    ws?.close(1000);
    if (this.playing) this.o.backend?.close();
    this.playing = "";
    this.idnLive = false;
  }

  private fallBack(why: string) {
    this.endIdn();
    if (!this.on) return;
    this.useWeb(`${why}. Playing over the server's socket (web audio) instead; turn the headphones off and on to try IDN media again.`);
    this.startRecheck(this.nodeGen);
  }

  /** While web audio plays: IDN media again once the Node connection `failedOn` was replaced. */
  private startRecheck(failedOn: number | null) {
    const backend = this.o.backend;
    if (!backend || failedOn === null || this.recheck) return;
    this.recheck = setInterval(() => {
      backend.node().then(
        (n) => {
          if (!this.recheck || !this.on || this.mode !== "web" || !nodeRenewed(failedOn, n.generation)) return;
          this.stopRecheck();
          this.o.web.stop();
          this.startIdn(backend);
        },
        () => {},
      );
    }, IDN_RECHECK_MS);
  }

  private stopRecheck() {
    if (this.recheck) clearInterval(this.recheck);
    this.recheck = null;
  }

  private useWeb(why: string) {
    this.mode = "web";
    this.why = why;
    this.o.web.start();
  }
}
