// "This PC" for the Console's Phones and Talk panel: the engineer's headphones (the desk's
// headphone bus played on this computer) and the talkback microphone (held to talk to the
// wedges, the in-ears or the room). The panel uses only this interface; the clients behind it
// (the headphones as IDN media or over their socket, the talkback socket) are the server's, the
// desktop shell's and the shared client's (`/api/v1/cantor/headphones`, `/api/v1/cantor/talkback`,
// Vesper's `talk` command).
//
// `pcAudioPort` is `LivePcAudio`, an adapter over `pcAudio` (../pcAudio.svelte.ts: the shared
// `MonitorClient` and `TalkbackClient` pointed at Cantor). The first press of Talk opens the
// microphone (the browser asks once); it stays open for the next press.

import type { Connection } from "@vesper/client";
import { pcAudio } from "../pcAudio.svelte";
import type { TalkTo } from "../cantorApi";

/** Where talk goes while held. */
export type TalkTarget = "wedges" | "inEars" | "room";

export const TALK_TARGETS: { id: TalkTarget; label: string; title: string }[] = [
  { id: "wedges", label: "Wedges", title: "Talk into the stage wedges (the aux mixes marked as wedges in Config)" },
  { id: "inEars", label: "In-ears", title: "Talk into the musicians' in-ear mixes" },
  { id: "room", label: "Room", title: "Talk into the room (the main mix, the PA turned down while you talk)" },
];

/** The headphones on this computer. */
export interface PhonesPort {
  /** This build can play the desk's headphones here. */
  readonly available: boolean;
  /** Playing (asked for: the socket may still be connecting). */
  readonly on: boolean;
  /** Sound is arriving. */
  readonly live: boolean;
  /** Why it can't play, in words. */
  readonly problem: string | null;
  /** While on: what plays it, IDN media (the desktop app) or web audio (the socket). */
  readonly mode: "idn" | "web" | null;
  /** Why that way, for the status's tooltip. */
  readonly why: string;
  start(): void;
  stop(): void;
}

/** The talkback microphone on this computer. */
export interface TalkPort {
  /** This build can send this computer's microphone to the desk. */
  readonly available: boolean;
  /** Held now. */
  readonly talking: boolean;
  /** Why it can't talk, in words. */
  readonly problem: string | null;
  /** Starts talking to `to` (hold); `release` stops. */
  press(to: TalkTarget): void;
  /** Starts talking into the in-ear mixes these phones listen to now (hold; Phones). */
  pressPhones(devices: string[]): void;
  release(): void;
}

export interface PcAudioPort {
  readonly phones: PhonesPort;
  readonly talk: TalkPort;
  /** Points the clients at `conn`, a server with `capabilities` (once per connection); the
   *  returned function closes them. */
  attach(conn: Connection, capabilities?: readonly string[]): () => void;
}

class LivePhones implements PhonesPort {
  readonly available = true;
  get on() {
    return pcAudio.phones?.on ?? false;
  }
  get live() {
    return pcAudio.phones?.live ?? false;
  }
  get problem() {
    return pcAudio.phones?.problem ?? null;
  }
  get mode() {
    return pcAudio.phones?.on ? pcAudio.phones.mode : null;
  }
  get why() {
    return pcAudio.phones?.why ?? "";
  }
  start() {
    pcAudio.phones?.start();
  }
  stop() {
    pcAudio.phones?.stop();
  }
}

class LiveTalk implements TalkPort {
  readonly available = true;
  /** Held (the pointer is down), whether or not the microphone is open yet. */
  private held = $state(false);
  get talking() {
    return this.held || (pcAudio.mic?.talking ?? false);
  }
  get problem() {
    return pcAudio.mic?.problem ?? pcAudio.mic?.talkError ?? null;
  }
  press(to: TalkTarget) {
    this.start({ wedges: to === "wedges", inEars: to === "inEars", room: to === "room" });
  }
  pressPhones(devices: string[]) {
    this.start({ wedges: false, inEars: false, room: false, devices: [...devices] });
  }
  private start(to: TalkTo) {
    pcAudio.to = to;
    const mic = pcAudio.mic;
    if (!mic) return;
    this.held = true;
    if (mic.on) {
      mic.press();
      return;
    }
    // The first press opens the microphone; talk starts once it is open, if still held.
    void mic.start().then(() => {
      if (this.held && pcAudio.mic === mic && mic.on) mic.press();
      else if (!mic.on) this.held = false;
    });
  }
  release() {
    this.held = false;
    pcAudio.mic?.release();
  }
}

/** "This PC" over the shared clients (`pcAudio`). */
export class LivePcAudio implements PcAudioPort {
  readonly phones = new LivePhones();
  readonly talk = new LiveTalk();
  attach(conn: Connection, capabilities?: readonly string[]): () => void {
    const detach = pcAudio.attach(conn, capabilities);
    return () => {
      this.talk.release();
      detach();
    };
  }
}

/** The Console's "This PC". */
export const pcAudioPort: PcAudioPort = new LivePcAudio();
