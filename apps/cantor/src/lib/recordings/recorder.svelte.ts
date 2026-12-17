// Cantor Live's recording and soundcheck state in the app: which channels the Record button
// records (Recordings page's choice, every channel on the desk by default), the recordings list
// (read on the Recordings page and after each change, every 2 s while one grows), the waveforms
// read (by recording and size), and a clock that ticks while the desk records or a soundcheck
// plays (the desk's state read again every second meanwhile: its places move without the desk's
// version moving).

import type { CantorMarker, CantorMarkerChange, CantorPeaks, CantorRecordings } from "$protocol";
import { errorText } from "@vesper/client";
import { addMarker, addMarkerNow, changeMarker, deleteMarker, deleteRecording, readPeaks, readRecordings, renameRecording } from "../cantorApi";
import { session } from "../session.svelte";
import { toasts } from "../toasts.svelte";
import { channelsInUse, peaksPath, readRecord, readSoundcheck, recordStart, recordStop } from "./recordings";

class Recorder {
  /** The channels to record (null: every channel on the desk when Record is pressed). */
  channels = $state<number[] | null>(null);
  /** The next recording's name (blank: the date and time). */
  name = $state("");
  /** The list as last read (null: not yet). */
  list = $state.raw<CantorRecordings | null>(null);
  /** Waveforms read, by `name|points|track`. */
  peaks = $state.raw<Record<string, CantorPeaks>>({});
  /** Now, ms: ticks while something runs (the clocks redraw from it). */
  now = $state(Date.now());
  busy = $state(false);

  private ticker: ReturnType<typeof setInterval> | null = null;
  private polls = 0;
  private listing: Promise<void> | null = null;

  /** The recording being made now (the desk's state). */
  get recording() {
    return readRecord(session.desk);
  }

  /** The soundcheck now (the desk's state). */
  get soundcheck() {
    return readSoundcheck(session.desk);
  }

  /** Every channel on the desk (not parked). */
  get inUse(): number[] {
    return channelsInUse(session.deskView?.channels ?? []);
  }

  /** The channels Record records now. */
  get chosen(): number[] {
    const inUse = this.inUse;
    return this.channels === null ? inUse : this.channels.filter((n) => n >= 1 && n <= (session.deskView?.channels.length ?? 32));
  }

  /** Keeps the clock ticking while the desk records or a soundcheck plays (`$effect` in the
   *  header: one per window). */
  follow(): () => void {
    const run = !!this.recording || !!this.soundcheck?.playing;
    if (run && !this.ticker) {
      this.ticker = setInterval(() => {
        this.now = Date.now();
        // The desk's state again every second (its places move without its version moving).
        if (++this.polls % 4 === 0) void session.reread();
        // The list every 2 s while a recording grows and the list is shown.
        if (this.recording && this.list && this.polls % 8 === 0) void this.refresh();
      }, 250);
    } else if (!run && this.ticker) {
      clearInterval(this.ticker);
      this.ticker = null;
      this.now = Date.now();
    }
    return () => {
      if (this.ticker) clearInterval(this.ticker);
      this.ticker = null;
    };
  }

  /** Reads the list (one read at a time). */
  async refresh(): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    if (this.listing) return this.listing;
    this.listing = (async () => {
      try {
        const l = await readRecordings(conn);
        if (session.conn === conn) this.list = l;
      } catch (e) {
        if (session.conn === conn) this.list = { recordings: [], library: false, problem: errorText(e) };
      } finally {
        this.listing = null;
      }
    })();
    return this.listing;
  }

  /** Reads a waveform (once per recording, size and track unless `again`). */
  async wave(name: string, points: number, track?: number, again = false): Promise<CantorPeaks | null> {
    const conn = session.conn;
    if (!conn) return null;
    const key = `${name}|${points}|${track ?? ""}`;
    if (!again && this.peaks[key]) return this.peaks[key];
    try {
      const p = await readPeaks(conn, peaksPath(name, points, track));
      if (session.conn === conn) this.peaks = { ...this.peaks, [key]: p };
      return p;
    } catch {
      return null;
    }
  }

  /** Starts recording the chosen channels (the name given, else the date and time). */
  async start(): Promise<boolean> {
    const chosen = this.chosen;
    if (chosen.length === 0) {
      toasts.push("warning", "Choose at least one channel to record");
      return false;
    }
    const ok = await this.run(async () => {
      await session.command([recordStart(chosen, this.inUse, this.name)]);
      this.name = "";
    });
    void this.refresh();
    return ok;
  }

  /** Stops the recording. */
  async stop(): Promise<boolean> {
    const ok = await this.run(() => session.command([recordStop()]));
    void this.refresh();
    return ok;
  }

  async rename(name: string, title: string): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await renameRecording(conn, name, title);
    });
  }

  async remove(name: string): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await deleteRecording(conn, name);
      this.peaks = Object.fromEntries(Object.entries(this.peaks).filter(([k]) => !k.startsWith(`${name}|`)));
    });
  }

  // ---- Markers ----

  /** The marker just dropped by hand (the header's name popover; null: none open). */
  dropped = $state<{ recording: string; marker: CantorMarker } | null>(null);

  /** Drops a marker in the recording being made, now (`agoMs`: how long ago the press was). */
  async markNow(agoMs = 0): Promise<CantorMarker | null> {
    const conn = session.conn;
    const rec = this.recording;
    if (!conn || !rec) return null;
    try {
      const m = await addMarkerNow(conn, { agoMs: Math.max(0, Math.min(10_000, Math.round(agoMs))) });
      this.dropped = { recording: rec.name, marker: m };
      void this.refresh();
      return m;
    } catch (e) {
      toasts.push("error", errorText(e));
      return null;
    }
  }

  /** A marker added to `recording` at `at` seconds. */
  async addMarkerAt(recording: string, at: number, name?: string): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await addMarker(conn, recording, { at: Math.max(0, Math.round(at * 1000) / 1000), ...(name ? { name } : {}) });
    });
  }

  /** A marker renamed, recoloured or moved. */
  async editMarker(recording: string, id: number, change: CantorMarkerChange): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await changeMarker(conn, recording, id, change);
    });
  }

  async removeMarker(recording: string, id: number): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await deleteMarker(conn, recording, id);
    });
  }

  /** Runs `fn`, a failure as a toast; whether it went. */
  async run(fn: () => Promise<void>): Promise<boolean> {
    this.busy = true;
    try {
      await fn();
      return true;
    } catch (e) {
      toasts.push("error", errorText(e));
      return false;
    } finally {
      this.busy = false;
    }
  }
}

export const recorder = new Recorder();
