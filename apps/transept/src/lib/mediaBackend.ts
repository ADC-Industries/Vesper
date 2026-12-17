// The desktop shell's IDN media commands (`src-tauri/src/media.rs`) behind an interface, so the
// video client can be tested with a fake one.

import type { TranseptVideoStream } from "$protocol";
import { isTauri } from "@vesper/client";
import { IDN_MEDIA_CAPABILITY, type MediaStatus } from "./media";

/** Which IDN Node the shell receives through. */
export interface MediaNode {
  via: "launcher" | "machine";
  device: string;
  /** The shell's connection to the Node: a new number when it was made again (the Launcher
   *  restarted, its link moved). */
  generation?: number;
}

export interface MediaBackend {
  /** Connects to this PC's IDN Node (rejects with why there is none). */
  node(): Promise<MediaNode>;
  /** Receives `stream` from `source`; pictures (ArrayBuffer) and statuses go to `onMessage`. */
  open(
    stream: TranseptVideoStream,
    source: string,
    max: { width: number; height: number },
    onMessage: (m: ArrayBuffer | MediaStatus) => void,
  ): Promise<void>;
  /** The last picture of `stream` was drawn: the next may come. */
  ready(stream: TranseptVideoStream): void;
  /** Stops `stream` (every stream without one). */
  close(stream?: TranseptVideoStream): void;
}

type Core = typeof import("@tauri-apps/api/core");

/** The shell's commands (the desktop app only). */
export function tauriMediaBackend(): MediaBackend {
  let core: Promise<Core> | null = null;
  const load = () => (core ??= import("@tauri-apps/api/core"));
  return {
    async node() {
      const { invoke } = await load();
      return invoke<MediaNode>("media_node");
    },
    async open(stream, source, max, onMessage) {
      const { invoke, Channel } = await load();
      const channel = new Channel<ArrayBuffer | MediaStatus>();
      channel.onmessage = onMessage;
      await invoke("media_open", { stream, source, maxWidth: max.width, maxHeight: max.height, channel });
    },
    ready(stream) {
      void load()
        .then(({ invoke }) => invoke("media_ready", { stream }))
        .catch(() => {});
    },
    close(stream) {
      void load()
        .then(({ invoke }) => invoke("media_close", { stream: stream ?? null }))
        .catch(() => {});
    },
  };
}

/** The shell's IDN media where the app may ask for it: the desktop app, and a server that offers
 *  it (`null`: the video socket only). */
export function idnBackend(capabilities: readonly string[] | undefined): MediaBackend | null {
  return isTauri() && (capabilities ?? []).includes(IDN_MEDIA_CAPABILITY) ? tauriMediaBackend() : null;
}
