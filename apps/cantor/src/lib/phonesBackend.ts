// The desktop shell's headphones commands (`src-tauri/src/phones.rs`: the desk's headphone bus
// received as IDN media through this PC's IDN Node and played on the chosen output) behind an
// interface, so the headphones client can be tested with a fake one.

import { isTauri } from "@vesper/client";

/** The capability of a server that offers the headphones as IDN media (`?format=idn`). */
export const IDN_PHONES_CAPABILITY = "cantorIdnHeadphones";

/** Which IDN Node the shell receives through. */
export interface PhonesNode {
  via: "launcher" | "machine";
  device: string;
  /** The shell's connection to the Node: a new number when it was made again (the Launcher
   *  restarted, its link moved). */
  generation?: number;
}

/** What the shell says of its receiver (`phones.rs`, the module's docs). */
export interface PhonesStatus {
  state: "connecting" | "connected" | "live" | "lost" | "failed";
  message?: string;
  /** How it arrived (`live`): IDN's words, e.g. "audio via machine". */
  via?: string;
  /** Sound held before the device, ms (`live`). */
  bufferMs?: number;
  /** The device's own buffer and output delay, ms (`live`). */
  outputMs?: number;
  underruns?: number;
}

/** An output device the shell can play on ("" the system's default). */
export interface PhonesOutput {
  id: string;
  label: string;
}

export interface PhonesBackend {
  /** Connects to this PC's IDN Node (rejects with why there is none). */
  node(): Promise<PhonesNode>;
  /** This PC's output devices (the default first). */
  outputs(): Promise<PhonesOutput[]>;
  /** Plays `channels` (left, right) of the IDN source `source` on `device` at `volume` (0–100);
   *  statuses go to `onStatus`. Replaces what played before. */
  open(source: string, channels: number[], device: string, volume: number, onStatus: (s: PhonesStatus) => void): Promise<void>;
  /** The volume from now on (0–100). */
  volume(v: number): void;
  /** Stops playing. */
  close(): void;
}

type Core = typeof import("@tauri-apps/api/core");

/** The shell's commands (the desktop app only). */
export function tauriPhonesBackend(): PhonesBackend {
  let core: Promise<Core> | null = null;
  const load = () => (core ??= import("@tauri-apps/api/core"));
  return {
    async node() {
      const { invoke } = await load();
      return invoke<PhonesNode>("phones_node");
    },
    async outputs() {
      const { invoke } = await load();
      return invoke<PhonesOutput[]>("phones_outputs");
    },
    async open(source, channels, device, volume, onStatus) {
      const { invoke, Channel } = await load();
      const channel = new Channel<PhonesStatus>();
      channel.onmessage = onStatus;
      await invoke("phones_open", { source, channels, device: device || null, volume, channel });
    },
    volume(v) {
      void load()
        .then(({ invoke }) => invoke("phones_volume", { volume: Math.round(v) }))
        .catch(() => {});
    },
    close() {
      void load()
        .then(({ invoke }) => invoke("phones_close"))
        .catch(() => {});
    },
  };
}

/** The shell's headphones where the app may ask for them: the desktop app, and a server that
 *  offers them (`null`: the headphones socket's sound only). */
export function idnPhonesBackend(capabilities: readonly string[] | undefined): PhonesBackend | null {
  return isTauri() && (capabilities ?? []).includes(IDN_PHONES_CAPABILITY) ? tauriPhonesBackend() : null;
}

/** Why the headphones play as web audio from the start (no IDN media to try). */
export function webOnlyReason(tauri: boolean, capabilities: readonly string[] | undefined): string {
  if (!tauri) return "The browser version plays the headphones over the server's socket (IDN media needs the Cantor app).";
  if (!(capabilities ?? []).includes(IDN_PHONES_CAPABILITY)) return "This server doesn't offer the headphones as IDN media: update it.";
  return "";
}
