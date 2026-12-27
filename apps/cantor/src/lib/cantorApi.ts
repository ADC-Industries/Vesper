// The Cantor API the shell uses (`/api/v1/cantor`, capability `cantor`; protocol README,
// "Cantor"): the server's status and the desk's state (`GET`), the setting (`PUT`, admins),
// desk commands (`PATCH`; wedges, PFL/AFL here; talk goes on the talkback socket, `talkCommand`'s
// body). The
// desk's state is the engine's own JSON (`CantorState.desk`); the shell reads only a few things
// from it, defensively (`deskInfo` in logic.ts).

import type { CantorCommand, CantorSources, CantorState, PatchCantor, PutCantor } from "$protocol";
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

/** Where talkback goes: the wedges (the aux buses Config marks), the in-ears (the IEM flow),
 *  the room (main). */
export interface TalkTo {
  wedges: boolean;
  inEars: boolean;
  room: boolean;
}

/** Vesper's `talk` command: talking on or off, to `to` (each destination set as given), the PA
 *  dimmed by `dimDb` while talking into the room (−40 to 0). */
export function talkCommand(on: boolean, to?: TalkTo, dimDb?: number): CantorCommand {
  const body: Record<string, unknown> = { on };
  if (to) {
    body.wedges = to.wedges;
    body.in_ears = to.inEars;
    body.room = to.room;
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
