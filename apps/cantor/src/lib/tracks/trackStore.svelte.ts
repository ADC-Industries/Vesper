// Cantor Live's tracks in the app: the desk's tracks folder (read on the Tracks page and after
// each change), a folder of WAVs being added (its stems uploaded one by one, then described:
// by its own `track.json` when it has one, else by the operator), and a clock that ticks while
// the player plays (the desk's state read again every second meanwhile: its place moves without
// the desk's version moving).

import type { CantorTracks, PutCantorTrack } from "$protocol";
import { errorText } from "@vesper/client";
import { deleteTrack, putTrack, readTracks, uploadStem } from "../cantorApi";
import { session } from "../session.svelte";
import { toasts } from "../toasts.svelte";
import { firstDescription, folderName, fromTrackJson, readPlayer } from "./tracks";

/** A folder being added. */
export interface Adding {
  folder: string;
  files: number;
  done: number;
  /** The file going up now. */
  now: string;
}

class TrackStore {
  list = $state.raw<CantorTracks | null>(null);
  busy = $state(false);
  adding = $state<Adding | null>(null);
  /** The description being edited (the dialog), and its track's folder. */
  editing = $state<{ folder: string; description: PutCantorTrack; isNew: boolean } | null>(null);
  now = $state(Date.now());
  private ticker: ReturnType<typeof setInterval> | null = null;
  private polls = 0;

  get player() {
    return readPlayer(session.desk);
  }

  /** Keeps the clock ticking while the player plays (`$effect` on the page). */
  follow(): () => void {
    const run = !!this.player?.playing;
    if (run && !this.ticker) {
      this.ticker = setInterval(() => {
        this.now = Date.now();
        if (++this.polls % 4 === 0) void session.reread();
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

  async refresh(): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    try {
      const l = await readTracks(conn);
      if (session.conn === conn) this.list = l;
    } catch (e) {
      if (session.conn === conn) this.list = { tracks: [], folder: "", problem: errorText(e) };
    }
  }

  /** Adds the picked folder (a `webkitdirectory` pick: every file with its relative path): its
   *  WAVs uploaded, then described by its own `track.json`, else the dialog opens. */
  async addFolder(picked: readonly File[]): Promise<void> {
    const conn = session.conn;
    if (!conn || picked.length === 0) return;
    const rel = (f: File) => (f as File & { webkitRelativePath?: string }).webkitRelativePath ?? "";
    const first = picked[0]!;
    // A folder pick: its top folder's name; a single file: its name.
    const folder = folderName(rel(first) ? (rel(first).split("/")[0] ?? "") : first.name.replace(/\.wav$/i, ""));
    // Only the folder's own files (not its subfolders').
    const own = picked.filter((f) => rel(f).split("/").length <= 2);
    const wavs = own.filter((f) => /\.wav$/i.test(f.name) && !f.name.startsWith("."));
    const json = own.find((f) => f.name.toLowerCase() === "track.json");
    if (!folder) {
      toasts.push("error", "That folder's name can't be used for a track");
      return;
    }
    if (wavs.length === 0) {
      toasts.push("error", `“${folder}” has no WAV files: a track is a folder of WAV stems`);
      return;
    }
    if (this.list?.tracks.some((t) => t.folder === folder)) {
      toasts.push("warning", `“${folder}” is there already: its stems are replaced by these`);
    }
    this.busy = true;
    this.adding = { folder, files: wavs.length, done: 0, now: "" };
    try {
      for (const f of wavs) {
        this.adding = { ...this.adding, now: f.name };
        this.list = await uploadStem(conn, folder, f.name, f);
        this.adding = { ...this.adding, done: this.adding.done + 1 };
      }
      const names = wavs.map((f) => f.name);
      let described = false;
      if (json) {
        try {
          const d = fromTrackJson(JSON.parse(await json.text()), folder, names);
          if (d) {
            this.list = await putTrack(conn, folder, d);
            described = true;
            toasts.push("info", `“${folder}” added with its own track.json`);
          }
        } catch (e) {
          toasts.push("warning", `“${folder}”'s track.json wasn't taken (${errorText(e)}): describe it here`);
        }
      }
      if (!described) this.editing = { folder, description: firstDescription(folder, names.sort()), isNew: true };
    } catch (e) {
      toasts.push("error", errorText(e));
    } finally {
      this.adding = null;
      this.busy = false;
    }
  }

  /** Writes the description being edited. */
  async save(): Promise<boolean> {
    const conn = session.conn;
    const e = this.editing;
    if (!conn || !e) return false;
    return this.run(async () => {
      this.list = await putTrack(conn, e.folder, e.description);
      this.editing = null;
    });
  }

  async remove(folder: string): Promise<boolean> {
    const conn = session.conn;
    if (!conn) return false;
    return this.run(async () => {
      this.list = await deleteTrack(conn, folder);
    });
  }

  /** Runs desk commands (a failure as a toast); whether they went. */
  async command(...c: Parameters<typeof session.command>[0]): Promise<boolean> {
    return this.run(async () => {
      await session.command(c);
    });
  }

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

export const trackStore = new TrackStore();
