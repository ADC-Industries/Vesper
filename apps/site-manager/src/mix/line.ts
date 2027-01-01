// The mix page's connection to the server: opened again by itself for as long as the page is
// open, and dropped when nothing came for a while (a tablet that left the Wi-Fi isn't told).
// The socket and the clock are given (unit tested).

import type { PackAsk, PackSays } from "$protocol";

/** `lost`: no connection; `noDesk`: the server is there, its sound desk isn't; `ended`: this
 *  device is archived or removed (asked again now and then: it may come back). */
export type LineState = "connecting" | "on" | "lost" | "noDesk" | "ended";

/** The close codes (protocol: `4003` no longer allowed, `PACK_CLOSE_NO_DESK`). */
const CLOSED_ENDED = 4003;
const CLOSED_NO_DESK = 4004;

/** Something comes at least once a second; after this long without, the line is dead. */
export const SILENT_MS = 5000;
/** The waits before trying again: short at first. */
const AGAIN_MS = [300, 1000, 2000, 3000];
const AGAIN_ENDED_MS = 10_000;

export interface Socket {
  onopen: (() => void) | null;
  onmessage: ((e: { data: unknown }) => void) | null;
  onclose: ((e: { code: number }) => void) | null;
  send(text: string): void;
  close(): void;
}

export interface LineEvents {
  state(s: LineState): void;
  /** A new connection, before anything came on it. */
  connected(): void;
  says(m: PackSays): void;
}

export class Line {
  private socket: Socket | null = null;
  private tries = 0;
  private open = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private silent: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly connect: () => Socket,
    private readonly on: LineEvents,
  ) {}

  start(): void {
    this.on.state("connecting");
    this.dial();
  }

  stop(): void {
    clearTimeout(this.timer);
    this.drop();
  }

  /** The device woke up or has a network again: no waiting. */
  now(): void {
    if (this.open || !this.timer) return;
    this.tries = 0;
    this.dial();
  }

  send(ask: PackAsk): void {
    if (this.open) this.socket?.send(JSON.stringify(ask));
  }

  private drop(): void {
    clearTimeout(this.silent);
    const s = this.socket;
    this.socket = null;
    this.open = false;
    if (!s) return;
    s.onopen = s.onmessage = s.onclose = null;
    s.close();
  }

  private dial(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.drop();
    const s = this.connect();
    this.socket = s;
    this.listen();
    s.onmessage = (e) => {
      this.listen();
      if (typeof e.data !== "string") return;
      if (!this.open) {
        this.open = true;
        this.tries = 0;
        this.on.connected();
        this.on.state("on");
      }
      this.on.says(JSON.parse(e.data) as PackSays);
    };
    s.onclose = (e) => this.gone(e.code === CLOSED_ENDED ? "ended" : e.code === CLOSED_NO_DESK ? "noDesk" : "lost");
  }

  private listen(): void {
    clearTimeout(this.silent);
    this.silent = setTimeout(() => this.gone("lost"), SILENT_MS);
  }

  private gone(why: "lost" | "noDesk" | "ended"): void {
    this.drop();
    this.on.state(why);
    const wait = why === "ended" ? AGAIN_ENDED_MS : AGAIN_MS[Math.min(this.tries++, AGAIN_MS.length - 1)]!;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.dial(), wait);
  }
}
