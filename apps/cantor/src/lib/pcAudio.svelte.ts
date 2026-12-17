// "This PC": the engineer's headphones and talkback microphone, for the Console's Phones and Talk
// panel. The headphones play the desk's headphone bus (what is soloed, PFL or AFL, else the main
// mix): as IDN media in the desktop app where the server offers it, else (and whenever that
// fails) over `/api/v1/cantor/headphones` (`HeadphonesClient`, phones.svelte.ts); the talkback
// microphone goes up
// `/api/v1/cantor/talkback` and is heard while held (hold-to-talk sends `talk` on and off to
// the destinations chosen, as text on that socket, so on and off keep their order). Both are the shared client's (`MonitorClient`, `TalkbackClient`);
// this file only points them at Cantor.
//
// For the panel: `pcAudio.attach(conn)` once per connection (returns the detach), then
// `pcAudio.phones` (start / stop / setVolume / on, live, solo, volume, problem) and
// `pcAudio.mic` (start / stop / press / release / on, connected, talking, busy, problem);
// `pcAudio.to` is where talk goes (set it before `press`), `pcAudio.dimDb` the PA dim.

import { MonitorClient, SESSION_HEADER, TalkbackClient, isTauri, withSessionParam, type Connection } from "@vesper/client";
import { STORAGE_PREFIX } from "./config";
import { talkCommand, type TalkTo } from "./cantorApi";
import { HeadphonesClient } from "./phones.svelte";
import { idnPhonesBackend, webOnlyReason } from "./phonesBackend";

/** A socket's URL on `conn` with its key and this window's site session. */
export function cantorSocket(conn: Connection, path: "/cantor/headphones" | "/cantor/talkback"): string {
  return withSessionParam(conn.rest.url(path, {}, true), conn.rest.sessionHeader()[SESSION_HEADER]);
}

/** Where this PC's headphones output device is kept for web audio (Config ▸ Monitoring & IEM;
 *  a browser's device id). */
export const PHONES_OUTPUT_KEY = `${STORAGE_PREFIX}phonesOutput`;

/** Where this PC's headphones output device is kept for IDN media (the desktop app's sound
 *  device, as the shell lists it; "" the default). */
export const PHONES_DEVICE_KEY = `${STORAGE_PREFIX}phonesDevice`;

/** The desktop app's chosen output device for IDN media ("" the default). */
export function phonesDevice(): string {
  try {
    return localStorage.getItem(PHONES_DEVICE_KEY) ?? "";
  } catch {
    return "";
  }
}

/** Talk's destinations when nothing was chosen yet: the wedges. */
export const DEFAULT_TALK_TO: TalkTo = { wedges: true, inEars: false, room: false };

/** The talk command's body for the talkback socket: on, to `to` (the PA dimmed by `dimDb` when
 *  the room is chosen); off alone. */
export function talkBody(on: boolean, to: TalkTo, dimDb: number): object {
  return talkCommand(on, on ? to : undefined, on && to.room ? dimDb : undefined).body as object;
}

class PcAudio {
  phones = $state.raw<HeadphonesClient | null>(null);
  mic = $state.raw<TalkbackClient | null>(null);
  /** Where talk goes while held. */
  to = $state<TalkTo>({ ...DEFAULT_TALK_TO });
  /** The PA dimmed this much while talking into the room, dB. */
  dimDb = $state(-10);

  /** Points both at `conn` (a server with `capabilities`); the returned function closes them. */
  attach(conn: Connection, capabilities?: readonly string[]): () => void {
    const url = () => cantorSocket(conn, "/cantor/headphones");
    const web = new MonitorClient(url, { volumeKey: `${STORAGE_PREFIX}phonesVolume`, outputKey: PHONES_OUTPUT_KEY });
    const phones = new HeadphonesClient({
      url,
      web,
      backend: idnPhonesBackend(capabilities),
      webOnly: webOnlyReason(isTauri(), capabilities),
      device: phonesDevice,
    });
    const mic = new TalkbackClient(() => cantorSocket(conn, "/cantor/talkback"), {
      talkBody: (on) => talkBody(on, this.to, this.dimDb),
    });
    this.phones = phones;
    this.mic = mic;
    return () => {
      phones.dispose();
      mic.dispose();
      if (this.phones === phones) this.phones = null;
      if (this.mic === mic) this.mic = null;
    };
  }
}

export const pcAudio = new PcAudio();
