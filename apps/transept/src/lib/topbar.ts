// The top bar's ON AIR / REC chips and the window's title, pure (unit tested): from the streams
// status (`GET /api/v1/transept/streams/status`, `transeptStreamsChanged`, at most once a second
// while anything runs, so the times tick with it).

import type { TranseptStreamsStatus } from "$protocol";
import { APP_FULL_NAME } from "./config";
import { clock } from "./streams";

export interface Chip {
  text: string;
  /** `live`: all is well; `warn`: amber (a destination reconnecting or struggling, a recording paused or struggling). */
  tone: "live" | "warn";
  title: string;
}

/**
 * ON AIR with the stream's time (the longest-running destination) while any destination is
 * live or connecting; amber while one is connecting, reconnecting or struggling. Null off air.
 */
export function airChip(status: TranseptStreamsStatus | null): Chip | null {
  const live = status?.streams.filter((s) => s.state !== "failed") ?? [];
  if (!live.length) return null;
  const time = clock(Math.max(...live.map((s) => s.durationS)));
  const trouble = live.filter((s) => s.state !== "live" || s.health !== "ok");
  const names = live.map((s) => s.name).join(", ");
  return {
    text: `ON AIR ${time}`,
    tone: trouble.length ? "warn" : "live",
    title: trouble.length
      ? `Live on ${names}; ${trouble.map((s) => `${s.name} ${s.state === "connecting" ? "is connecting" : s.state === "reconnecting" ? "is reconnecting" : "is struggling"}`).join(", ")}. Click: Config ▸ Streaming`
      : `Live on ${names}. Click: Config ▸ Streaming`,
  };
}

/** REC with the recording's time while recording (PAUSED while paused; amber when paused or struggling). Null otherwise. */
export function recChip(status: TranseptStreamsStatus | null): Chip | null {
  const rec = status?.recording;
  if (!rec || rec.state === "failed") return null;
  const time = clock(rec.durationS);
  if (rec.paused) return { text: `PAUSED ${time}`, tone: "warn", title: `The recording is paused (${rec.file}). Click: Config ▸ Recording` };
  const ok = rec.state === "live" && rec.health === "ok";
  return { text: `REC ${time}`, tone: ok ? "live" : "warn", title: `Recording ${rec.file}${ok ? "" : `: ${rec.problem ?? rec.error ?? (rec.state === "connecting" ? "starting" : "struggling")}`}. Click: Config ▸ Recording` };
}

/** The window's title: `Vesper Transept — <server name>`, with `· ON AIR` while live. */
export function windowTitle(server: string | null | undefined, onAir: boolean): string {
  const base = server ? `${APP_FULL_NAME} — ${server}` : APP_FULL_NAME;
  return onAir ? `${base} · ON AIR` : base;
}
