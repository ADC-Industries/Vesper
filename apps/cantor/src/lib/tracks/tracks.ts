// Cantor Live's track player, pure (unit tested): what the desk's state says about the player
// (`player`, IDN's §M.32, read defensively), the player patch (`settings.player_patch`) and the
// channels for the ears only (`settings.channels[].iem_only`); the desk commands that drive it
// (IDN's own `player_*` and Vesper's `set_list`, through `PATCH /cantor`); a track's
// description from a folder of WAVs (each stem's role guessed from its file name) or from the
// folder's own `track.json`; bars and beats.

import type { CantorCommand, CantorCountIn, CantorTrack, PutCantorTrack } from "$protocol";

/** A section of a loaded track. */
export interface PlayerSection {
  id: number;
  name: string;
  /** Seconds from the track's start. */
  at: number;
  kind: string | null;
  color: string | null;
}

/** A track of the loaded set list. */
export interface PlayerTrack {
  folder: string;
  name: string;
  seconds: number;
  tempo: number | null;
  /** Beats a bar, the note a beat is. */
  timeSignature: [number, number];
  countIn: CantorCountIn;
  sections: PlayerSection[];
  /** Read and ready to play. */
  ready: boolean;
  error: string | null;
}

/** The player now (the state's `player`). */
export interface PlayerNow {
  /** The current track's folder (cued or playing). */
  track: string;
  current: number;
  tracks: PlayerTrack[];
  playing: boolean;
  countingIn: boolean;
  /** Seconds into the current track when the state was read. */
  position: number;
  section: { id: number; name: string } | null;
  /** A jump waiting for the bar line. */
  queued: { id: number; name: string } | null;
  /** The section looped (vamp). */
  looping: { from: number; to: number; name: string } | null;
  /** The track's stem roles that play on no channel. */
  unpatched: string[];
  roles: string[];
  underruns: number;
  error: string | null;
}

const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
const num = (v: unknown, d = 0): number => (typeof v === "number" && Number.isFinite(v) ? v : d);
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
const arr = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

function named(v: unknown): { id: number; name: string } | null {
  const o = obj(v);
  const name = str(o?.name);
  return o && name !== null ? { id: num(o.id), name } : null;
}

/** The player, from the desk's state (null: not loaded). */
export function readPlayer(desk: unknown): PlayerNow | null {
  const p = obj(obj(desk)?.player);
  if (!p) return null;
  const tracks: PlayerTrack[] = arr(p.tracks).flatMap((t) => {
    const o = obj(t);
    if (!o) return [];
    const ts = arr(o.time_signature).map((x) => num(x));
    return [
      {
        folder: str(o.folder) ?? "",
        name: str(o.name) ?? str(o.folder) ?? "",
        seconds: num(o.seconds),
        tempo: typeof o.tempo_bpm === "number" ? o.tempo_bpm : null,
        timeSignature: [ts[0] || 4, ts[1] || 4],
        countIn: o.count_in === "own" ? "own" : "desk",
        sections: arr(o.sections).flatMap((s) => {
          const so = obj(s);
          if (!so) return [];
          return [{ id: num(so.id), name: str(so.name) ?? "", at: num(so.at_s), kind: str(so.kind), color: str(so.color) }];
        }),
        ready: o.ready !== false,
        error: str(o.error),
      },
    ];
  });
  const loop = obj(p.looping);
  return {
    track: str(p.track) ?? tracks[num(p.current)]?.folder ?? "",
    current: num(p.current),
    tracks,
    playing: p.playing === true,
    countingIn: p.counting_in === true,
    position: num(p.position_s),
    section: named(p.section),
    queued: named(p.queued),
    looping: loop ? { from: num(loop.from_s), to: num(loop.to_s), name: named(loop.section)?.name ?? "" } : null,
    unpatched: arr(p.unpatched).flatMap((r) => (typeof r === "string" ? [r] : [])),
    roles: arr(p.roles).flatMap((r) => (typeof r === "string" ? [r] : [])),
    underruns: num(p.underruns),
    error: str(p.error),
  };
}

/** The current track of the player. */
export function currentTrack(p: PlayerNow | null): PlayerTrack | null {
  if (!p) return null;
  return p.tracks.find((t) => t.folder === p.track) ?? p.tracks[p.current] ?? null;
}

/** Where the player is now (between reads of the state): moving while it plays (turning in a
 *  looped section), held otherwise. */
export function playerAt(p: PlayerNow, readAtMs: number, nowMs: number): number {
  if (!p.playing || p.countingIn) return p.position;
  let at = p.position + Math.max(0, nowMs - readAtMs) / 1000;
  const l = p.looping;
  if (l && l.to > l.from && at >= l.to) at = l.from + ((at - l.from) % (l.to - l.from));
  const len = currentTrack(p)?.seconds ?? 0;
  return len > 0 ? Math.min(at, len) : at;
}

/** The bar and beat (both from 1) at `seconds` into a track (null: no tempo). */
export function barBeat(seconds: number, tempo: number | null, timeSignature: [number, number]): { bar: number; beat: number } | null {
  if (!tempo || tempo <= 0) return null;
  // The tempo counts the time signature's beats.
  const beat = Math.floor((Math.max(0, seconds) * tempo) / 60 + 1e-6);
  const per = Math.max(1, timeSignature[0]);
  return { bar: Math.floor(beat / per) + 1, beat: (beat % per) + 1 };
}

/** The section of the current track `seconds` is in (null: before the first). */
export function sectionAt(t: PlayerTrack | null, seconds: number): PlayerSection | null {
  let s: PlayerSection | null = null;
  for (const x of t?.sections ?? []) if (x.at <= seconds + 1e-6) s = x;
  return s;
}

// ---- Commands (IDN's `player_*`, Vesper's `set_list`) ----

export const loadSet = (tracks: readonly string[]): CantorCommand => ({ cmd: "player_load", body: { tracks: [...tracks] } });
export const unload = (): CantorCommand => loadSet([]);
export const play = (track?: string, section?: string): CantorCommand => ({
  cmd: "player_play",
  body: { ...(track ? { track } : {}), ...(section ? { section } : {}) },
});
export const pause = (): CantorCommand => ({ cmd: "player_pause", body: {} });
/** Stop with a fade of `fadeS` seconds (0–10), back to the track's start. */
export const stop = (fadeS: number): CantorCommand => ({ cmd: "player_stop", body: { fade_s: Math.max(0, Math.min(10, fadeS)) } });
export const next = (): CantorCommand => ({ cmd: "player_next", body: {} });
/** To `section`: at the next bar line, or at once (`now`). */
export const jump = (section: string, now: boolean): CantorCommand => ({ cmd: "player_jump", body: { section, now } });
/** Loops the section playing (or `section`) until let go. */
export const vamp = (on: boolean, section?: string): CantorCommand => ({ cmd: "player_loop", body: { on, ...(section ? { section } : {}) } });
export const countIn = (bars: number): CantorCommand => ({ cmd: "player_count_in", body: { bars: Math.max(1, Math.min(8, Math.round(bars))) } });
export const setList = (tracks: readonly string[]): CantorCommand => ({ cmd: "set_list", body: { tracks: [...tracks] } });
/** Stem role `role` onto desk channel `channel` (from 1), or off (null). */
export const patchRole = (role: string, channel: number | null): CantorCommand => ({ cmd: "player_patch", body: { role, channel } });
/** Channel `n` for the musicians' ears only (the IEM mixes; never main, an aux or a recording). */
export const earOnly = (n: number, on: boolean): CantorCommand => ({ cmd: "channel", body: { n, iem_only: on } });

/** The commands that start the current (cued) track: counted in by the desk's click (`bars`)
 *  when the track has no count-in of its own, else played (its own count-in is in its click). */
export function startCurrent(t: Pick<PlayerTrack, "countIn"> | null, bars: number): CantorCommand {
  return t?.countIn === "own" ? play() : countIn(bars);
}

/** The set list with `folder` moved by `by` places (−1 up, +1 down). */
export function moveIn(list: readonly string[], folder: string, by: number): string[] {
  const i = list.indexOf(folder);
  const j = i + by;
  if (i < 0 || j < 0 || j >= list.length) return [...list];
  const out = [...list];
  out.splice(i, 1);
  out.splice(j, 0, folder);
  return out;
}

// ---- The patch ----

/** The player patch: stem role → desk channel (from 1). */
export function readPatch(desk: unknown): Record<string, number> {
  const p = obj(obj(obj(desk)?.settings)?.player_patch);
  const out: Record<string, number> = {};
  for (const [k, v] of Object.entries(p ?? {})) if (typeof v === "number" && v >= 1) out[k] = v;
  return out;
}

/** The channels (from 1) for the ears only. */
export function earOnlyChannels(desk: unknown): number[] {
  return arr(obj(obj(desk)?.settings)?.channels).flatMap((c, i) => (obj(c)?.iem_only === true ? [i + 1] : []));
}

/** Roles that belong in the ears only (the click and the guide). */
export const EAR_ROLES = ["click", "guide"] as const;
export const isEarRole = (role: string): boolean => (EAR_ROLES as readonly string[]).includes(role.toLowerCase());

/** The ear roles patched onto a channel that isn't for the ears only: the room would hear them. */
export function earWarnings(patch: Record<string, number>, earOnly: readonly number[]): { role: string; channel: number }[] {
  return Object.entries(patch)
    .filter(([role, ch]) => isEarRole(role) && !earOnly.includes(ch))
    .map(([role, channel]) => ({ role, channel }));
}

/** Every stem role of the tracks named (in their order, each once). */
export function rolesOf(tracks: readonly Pick<CantorTrack, "folder" | "stems">[], folders?: readonly string[]): string[] {
  const out: string[] = [];
  for (const t of tracks) {
    if (folders && !folders.includes(t.folder)) continue;
    for (const s of t.stems) if (s.role && !out.includes(s.role)) out.push(s.role);
  }
  return out;
}

// ---- Describing a track ----

/** The roles offered for a stem (any other may be typed). */
export const ROLES = ["click", "guide", "drums", "percussion", "bass", "keys", "guitar", "vocals", "pads", "strings", "other"] as const;

/** A stem's role guessed from its file name ("03 Click.wav" → click). */
export function guessRole(file: string): string {
  const f = file.toLowerCase().replace(/\.wav$/, "");
  const rules: [RegExp, string][] = [
    [/click|metronome|met\b/, "click"],
    [/guide|cue|count/, "guide"],
    [/drum|kit|kick|snare/, "drums"],
    [/perc|shaker|tamb/, "percussion"],
    [/bass|sub\b/, "bass"],
    [/key|piano|organ|synth|rhodes|b3/, "keys"],
    [/gtr|guitar|eg\d|ag\d|acoustic|electric/, "guitar"],
    [/vox|vocal|bgv|choir|harmony/, "vocals"],
    [/pad/, "pads"],
    [/string|violin|cello/, "strings"],
  ];
  return rules.find(([r]) => r.test(f))?.[1] ?? "other";
}

/** A track folder's name from a picked folder's name: what the server takes (no / \ :, no
 *  leading dot, at most 100 characters). */
export function folderName(name: string): string {
  return name
    .replace(/[/\\:]/g, " ")
    .replace(/[\u0000-\u001f]/g, "")
    .trim()
    .replace(/^\.+/, "")
    .trim()
    .slice(0, 100)
    .trim();
}

/** A first description of a folder of WAVs: its name, 120 bpm in 4/4, the desk's count-in, each
 *  file a stem with its role guessed, no sections. */
export function firstDescription(folder: string, files: readonly string[]): PutCantorTrack {
  return {
    name: folder,
    tempoBpm: 120,
    timeSignature: [4, 4],
    countIn: "desk",
    stems: files.map((file) => ({ file, role: guessRole(file), name: file.replace(/\.wav$/i, ""), channels: 0 })),
    sections: [],
  };
}

/** A description from the folder's own `track.json` (IDN's keys), the files it names that are
 *  there; null when it isn't one. */
export function fromTrackJson(json: unknown, folder: string, files: readonly string[]): PutCantorTrack | null {
  const o = obj(json);
  if (!o) return null;
  const stems = arr(o.stems).flatMap((s) => {
    const so = obj(s);
    const file = str(so?.file);
    const role = str(so?.role);
    return so && file && role && files.includes(file) ? [{ file, role: role.toLowerCase(), name: str(so.name) ?? "", channels: 0 }] : [];
  });
  if (stems.length === 0) return null;
  const ts = arr(o.time_signature).map((x) => num(x));
  return {
    name: str(o.name) ?? folder,
    tempoBpm: typeof o.tempo_bpm === "number" ? o.tempo_bpm : undefined,
    timeSignature: [ts[0] || 4, ts[1] || 4],
    countIn: o.count_in === "own" ? "own" : "desk",
    stems,
    sections: arr(o.sections).flatMap((s) => {
      const so = obj(s);
      const name = str(so?.name);
      return so && name ? [{ name, at: num(so.at), ...(str(so.kind) ? { kind: str(so.kind)! } : {}), ...(str(so.color) ? { color: str(so.color)! } : {}) }] : [];
    }),
  };
}

/** The description of a track already on the server, to edit. */
export function descriptionOf(t: CantorTrack): PutCantorTrack {
  if (!t.described || t.stems.length === 0) return firstDescription(t.folder, t.files);
  // Files added since: offered too, as "other".
  const extra = t.files.filter((f) => !t.stems.some((s) => s.file === f));
  return {
    name: t.name,
    tempoBpm: t.tempoBpm,
    timeSignature: t.timeSignature,
    countIn: t.countIn,
    stems: [...t.stems, ...extra.map((file) => ({ file, role: guessRole(file), name: file.replace(/\.wav$/i, ""), channels: 0 }))],
    sections: t.sections,
  };
}

/** A section's start from a bar number (from 1) at a tempo and time signature. */
export function barToSeconds(bar: number, tempo: number, timeSignature: [number, number]): number {
  return Math.round(((Math.max(1, bar) - 1) * Math.max(1, timeSignature[0]) * 60 * 1000) / Math.max(1, tempo)) / 1000;
}
