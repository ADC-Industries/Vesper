// Audio inputs: the box's logical audio inputs with their capture device (`GET /audio-inputs`,
// read on first use and again on `documentChanged` audioInput / audioInputBinding and after a
// reconnect), the machine's capture devices (`GET /audio-input-devices`), and their changes.
// What is on, the level and the device's state come with the show state (`audio.inputs`); the
// meters with `audioLevels`.

import type { AudioInputDeviceInfo, AudioInputEntry, AudioInputMode } from "$protocol";
import { session } from "./session.svelte";
import { errorText } from "@vesper/client";
import { changes } from "./events";
import { routesFor } from "../pages/settings/audioInputs";

class AudioInputsState {
  list = $state.raw<AudioInputEntry[]>([]);
  loaded = $state(false);
  devices = $state.raw<AudioInputDeviceInfo[]>([]);
  private wanted = false;

  /** Follows the connection. Returns the unsubscribe function. */
  attach(): () => void {
    const conn = session.conn;
    if (!conn) return () => {};
    this.list = [];
    this.loaded = false;
    this.devices = [];
    const offs = [
      conn.onSynced(() => {
        if (this.wanted) void this.load();
      }),
      changes.on("documentChanged", (e) => {
        if (this.wanted && (e.kind === "audioInput" || e.kind === "audioInputBinding")) void this.load();
      }),
    ];
    return () => offs.forEach((o) => o());
  }

  /** Reads the list once (pages that show inputs call this). */
  ensure(): void {
    if (this.wanted) return;
    this.wanted = true;
    void this.load();
  }

  async load(): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    try {
      const r = await conn.rest.audioInputs();
      if (session.conn !== conn) return;
      this.list = r;
    } catch {
      if (session.conn === conn) this.list = [];
    }
    this.loaded = true;
  }

  async loadDevices(): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    try {
      const r = await conn.rest.audioInputDevices();
      if (session.conn === conn) this.devices = r;
    } catch {
      if (session.conn === conn) this.devices = [];
    }
  }

  /** Adds an input on `device` (if given), its channels from the device's count. */
  async create(device: string | null): Promise<void> {
    const channels = this.devices.find((d) => d.name === device)?.channels ?? 2;
    await this.guard("Adding the audio input", (conn) =>
      conn.rest.createAudioInput({
        ...(device ? { source: { type: "device", name: device } } : {}),
        audio: { channels: routesFor(channels === 1 ? "mono:0" : "stereo:0") },
      }),
    );
  }

  /** Changes an input (`source`: a device name, null = unbind). */
  async update(v: AudioInputEntry, change: { name?: string; mode?: AudioInputMode; device?: string | null; channels?: string; levelDb?: number; muted?: boolean }): Promise<void> {
    await this.guard("Changing the audio input", (conn) => {
      const { revision, source, ...doc } = v;
      const next = "device" in change ? (change.device ? { type: "device" as const, name: change.device } : null) : (source ?? null);
      const audio = { ...(doc.audio ?? {}) };
      if (change.channels !== undefined) audio.channels = routesFor(change.channels);
      if (change.levelDb !== undefined) audio.volumeDb = change.levelDb;
      if (change.muted !== undefined) audio.muted = change.muted;
      return conn.rest.updateAudioInput({ ...doc, name: change.name ?? doc.name, mode: change.mode ?? doc.mode, audio, source: next }, revision);
    });
  }

  async remove(v: AudioInputEntry): Promise<void> {
    await this.guard("Deleting the audio input", (conn) => conn.rest.deleteAudioInput(v.id, v.revision));
  }

  private async guard(what: string, fn: (conn: NonNullable<typeof session.conn>) => Promise<unknown>): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    try {
      await fn(conn);
    } catch (e) {
      conn.pushNotice("error", `${what} failed: ${errorText(e)}`);
    }
    await this.load();
  }
}

export const audioInputsState = new AudioInputsState();
