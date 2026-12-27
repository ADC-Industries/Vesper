// Transcripts of the desk's recordings (the shared TranscriptDialog's data): the status followed
// at the server this window is on, and what a recording's Transcript button and badge say.

import type { CantorRecording, TranscriptJob, TranscriptsStatus } from "$protocol";
import { TRANSCRIPTS_CAPABILITY, TranscriptsWatch } from "@vesper/client";
import { session } from "../session.svelte";

export const transcripts = new TranscriptsWatch((fn) => (session.conn ? fn(session.conn.rest) : Promise.reject(new Error("Not connected"))));

/** The server makes transcripts (an older one doesn't). */
export const hasTranscripts = () => !!session.server?.capabilities.includes(TRANSCRIPTS_CAPABILITY);

/** Why `r` can't have one, or null. */
export function transcriptBlocked(r: Pick<CantorRecording, "growing" | "place" | "libraryId">): string | null {
  if (r.growing) return "Stop the recording first";
  if (r.place !== "library") return "Only recordings in the media library can have a transcript";
  if (!r.libraryId) return "The media library is still taking this recording in";
  return null;
}

/** The badge under a recording's name: one being made, or that there is one. */
export function transcriptBadge(kept: readonly string[] | undefined, job: TranscriptJob | null, st: TranscriptsStatus | null): string | null {
  if (job) return job.state === "queued" ? "Transcript waiting" : `Transcript ${st?.busy ? "paused at" : "being made:"} ${Math.round(job.progress * 100)} %`;
  return kept?.length ? "Has a transcript" : null;
}
