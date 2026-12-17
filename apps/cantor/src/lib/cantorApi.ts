// The Cantor API the shell uses (`/api/v1/cantor`, capability `cantor`; protocol README,
// "Cantor"): the server's status and the desk's state (`GET`), the setting (`PUT`, admins),
// desk commands (`PATCH`; wedges, PFL/AFL here; talk goes on the talkback socket, `talkCommand`'s
// body). The
// desk's state is the engine's own JSON (`CantorState.desk`); the shell reads only a few things
// from it, defensively (`deskInfo` in logic.ts).

import type {
  CantorCommand,
  CantorMarker,
  CantorMarkerChange,
  CantorPeaks,
  CantorRecordings,
  CantorTracks,
  PostCantorMarker,
  PutCantorTrack,
  CantorSurfaces,
  PutCantorSurfaces,
  CantorSources,
  CantorState,
  CantorVoice,
  CantorVoicePairing,
  CantorVoiceSends,
  PatchCantor,
  PatchCantorVoiceDevice,
  PutCantor,
  PutCantorVoiceSetup,
} from "$protocol";
import type { Connection } from "@vesper/client";

/** Reads Cantor's status and the desk's state. */
export const readCantor = (conn: Connection) => conn.rest.get<CantorState>("/cantor");

/** Turns Cantor on or off (admins). */
export const putCantor = (conn: Connection, body: PutCantor) => conn.rest.request<CantorState>("PUT", "/cantor", body);

/** The site's IDN audio sources the desk can take (Config). */
export const readSources = (conn: Connection) => conn.rest.get<CantorSources>("/cantor/sources");

/** The desk's block size from now on (admins): a running desk restarts with it. */
export const putBlock = (conn: Connection, block: number) => putCantor(conn, { enabled: true, block });

/** Runs desk commands in order (`PATCH /cantor`; the role the commands need). */
export const patchCantor = (conn: Connection, commands: CantorCommand[]) =>
  conn.rest.request<CantorState>("PATCH", "/cantor", { commands } satisfies PatchCantor);

/** Where talkback goes: the wedges (the aux buses Config marks), every in-ear mix, the room
 *  (main); `devices`: the in-ear mixes these phones listen to now (their ids). */
export interface TalkTo {
  wedges: boolean;
  inEars: boolean;
  room: boolean;
  devices?: string[];
}

/** Vesper's `talk` command: talking on or off, to `to` (each destination set as given), the PA
 *  dimmed by `dimDb` while talking into the room (−40 to 0). */
export function talkCommand(on: boolean, to?: TalkTo, dimDb?: number): CantorCommand {
  const body: Record<string, unknown> = { on };
  if (to) {
    body.wedges = to.wedges;
    body.in_ears = to.inEars;
    body.room = to.room;
    body.devices = to.devices ?? [];
  }
  if (dimDb !== undefined) body.dim_db = Math.min(0, Math.max(-40, dimDb));
  return { cmd: "talk", body };
}

/** Which aux buses (from 1) are the stage's wedges (admins). */
export const setWedges = (conn: Connection, aux: number[]) => patchCantor(conn, [{ cmd: "wedges", body: { aux } }]);

/** The channel the PC's talkback microphone plays on (admins; 0: none). */
export const setTalkbackChannel = (conn: Connection, n: number) => patchCantor(conn, [{ cmd: "talkback_channel", body: { n } }]);

/** Solo heard after the fader (AFL) or before it (PFL) in the headphones (operators). */
export const setSoloAfl = (conn: Connection, afl: boolean) => patchCantor(conn, [{ cmd: "desk", body: { solo_afl: afl } }]);

/** The CLAP/VST3 plugins on the server (`rescan`: looked for again, admins). */
export const readPluginList = (conn: Connection, rescan = false) => conn.rest.get<unknown>(`/cantor/plugins${rescan ? "?rescan=1" : ""}`);

/** A plugin's parameters (`query`: `channel=N&index=I` or `fx=K&index=I`, fx.ts `paramsQuery`). */
export const readPluginParams = (conn: Connection, query: string) => conn.rest.get<unknown>(`/cantor/plugin-params?${query}`);

// ---- Recordings (`/cantor/recordings`, `/cantor/peaks`): Cantor Live's multitrack recordings ----

/** The desk's recordings, newest first (the one being made first, `growing`). */
export const readRecordings = (conn: Connection) => conn.rest.get<CantorRecordings>("/cantor/recordings");

/** A recording's waveform (`path` from recordings.ts `peaksPath`). */
export const readPeaks = (conn: Connection, path: string) => conn.rest.get<CantorPeaks>(path);

/** A recording in the media library renamed (its title; empty: its name again). */
export const renameRecording = (conn: Connection, name: string, title: string) =>
  conn.rest.request<CantorRecordings>("PATCH", `/cantor/recordings/${encodeURIComponent(name)}`, { title });

/** A recording in the media library deleted (into the library's trash). */
export const deleteRecording = (conn: Connection, name: string) =>
  conn.rest.request<CantorRecordings>("DELETE", `/cantor/recordings/${encodeURIComponent(name)}`);

// ---- Markers (`/cantor/markers`, `/cantor/recordings/{name}/markers`): Cantor Live 3 ----

/** A marker in the recording being made, now (less `agoMs`, the press's delay). */
export const addMarkerNow = (conn: Connection, body: PostCantorMarker) => conn.rest.request<CantorMarker>("POST", "/cantor/markers", body);

const markersPath = (name: string) => `/cantor/recordings/${encodeURIComponent(name)}/markers`;

/** A marker added to a recording at `at` seconds. */
export const addMarker = (conn: Connection, recording: string, body: CantorMarkerChange) => conn.rest.request<CantorRecordings>("POST", markersPath(recording), body);

/** A marker renamed, recoloured (empty: none) or moved. */
export const changeMarker = (conn: Connection, recording: string, id: number, body: CantorMarkerChange) =>
  conn.rest.request<CantorRecordings>("PATCH", `${markersPath(recording)}/${id}`, body);

/** A marker deleted. */
export const deleteMarker = (conn: Connection, recording: string, id: number) => conn.rest.request<CantorRecordings>("DELETE", `${markersPath(recording)}/${id}`);

// ---- Tracks (`/cantor/tracks`): the track player's backing tracks (Cantor Live 3) ----

const trackPath = (folder: string) => `/cantor/tracks/${encodeURIComponent(folder)}`;

/** The tracks in the desk's tracks folder. */
export const readTracks = (conn: Connection) => conn.rest.get<CantorTracks>("/cantor/tracks");

/** A stem uploaded into a track's folder (made when new); a stem takes its time (10 minutes). */
export const uploadStem = (conn: Connection, folder: string, file: string, data: Blob) =>
  conn.rest.request<CantorTracks>("PUT", `${trackPath(folder)}/files/${encodeURIComponent(file)}`, data, undefined, { timeoutMs: 600_000 });

/** A track's `track.json` written from what the operator entered. */
export const putTrack = (conn: Connection, folder: string, body: PutCantorTrack) => conn.rest.request<CantorTracks>("PUT", trackPath(folder), body);

/** A track deleted (its whole folder). */
export const deleteTrack = (conn: Connection, folder: string) => conn.rest.request<CantorTracks>("DELETE", trackPath(folder));

// ---- Control surfaces (`/cantor/surfaces`, admins): Mackie Control and OSC (Cantor Live 3) ----

/** The control surfaces as set and running, and this machine's MIDI ports. */
export const readSurfaces = (conn: Connection) => conn.rest.get<CantorSurfaces>("/cantor/surfaces");

/** The control surfaces as wanted (both given). */
export const putSurfaces = (conn: Connection, body: PutCantorSurfaces) => conn.rest.request<CantorSurfaces>("PUT", "/cantor/surfaces", body);

// ---- Phones (`/cantor/voice…`): the musicians' phones, IDN Voice talkback, in-ear mixes ----

/** The phones, the talkback channel and where it goes. */
export const readVoice = (conn: Connection) => conn.rest.get<CantorVoice>("/cantor/voice");

/** The talkback channel's name, latency mode and desk channel (admins). */
export const putVoiceSetup = (conn: Connection, body: PutCantorVoiceSetup) => conn.rest.request<CantorVoice>("PUT", "/cantor/voice/setup", body);

/** Where the phones' talkback goes on the desk (`confirm`: the main mix or the stream asked). */
export const putVoiceSends = (conn: Connection, sends: CantorVoiceSends, confirm = false) =>
  conn.rest.request<CantorVoice>("PUT", "/cantor/voice/sends", { ...sends, confirm });

/** A new phone: its pairing code and QR code. */
export const addVoiceDevice = (conn: Connection) => conn.rest.request<CantorVoicePairing>("POST", "/cantor/voice/devices");

/** A phone's name, mute, mixes or expiry. */
export const patchVoiceDevice = (conn: Connection, id: string, body: PatchCantorVoiceDevice) =>
  conn.rest.request<CantorVoice>("PATCH", `/cantor/voice/devices/${encodeURIComponent(id)}`, body);

/** A phone archived (off, kept in the list). */
export const archiveVoiceDevice = (conn: Connection, id: string) =>
  conn.rest.request<CantorVoice>("POST", `/cantor/voice/devices/${encodeURIComponent(id)}/archive`);

/** An archived phone that had paired back on, with the sign-in it had (no new code). */
export const reactivateVoiceDevice = (conn: Connection, id: string) =>
  conn.rest.request<CantorVoice>("POST", `/cantor/voice/devices/${encodeURIComponent(id)}/reactivate`);

/** A new pairing code for a phone not paired now (it replaces the phone's sign-in). */
export const newVoiceCode = (conn: Connection, id: string) =>
  conn.rest.request<CantorVoicePairing>("POST", `/cantor/voice/devices/${encodeURIComponent(id)}/code`);

/** A phone removed. */
export const removeVoiceDevice = (conn: Connection, id: string) => conn.rest.request<CantorVoice>("DELETE", `/cantor/voice/devices/${encodeURIComponent(id)}`);

/** Every phone removed. */
export const removeAllVoiceDevices = (conn: Connection) => conn.rest.request<CantorVoice>("DELETE", "/cantor/voice/devices");
