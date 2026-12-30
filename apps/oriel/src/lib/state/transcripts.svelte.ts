// Transcripts of the sounds and videos Oriel lists (the shared TranscriptDialog's data): the file whose
// transcript is open, and the status followed at the server that keeps the media library (a show
// box: the Codex box).

import { TRANSCRIPTS_CAPABILITY, TranscriptsWatch, errorText } from "@vesper/client";
import { libraryItemId } from "../pages/library/previewCopy";
import { libraryPage } from "./library.svelte";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { siteState } from "./site.svelte";

class Transcripts {
  readonly watch = new TranscriptsWatch((fn) => libraryPage.onCodexBox((rest) => fn(rest)));
  /** The sound or video: its place in the media library. */
  sound = $state.raw<{ item: string; name: string } | null>(null);

  /** The server makes them (an older one doesn't). */
  get offered(): boolean {
    return siteState.has(TRANSCRIPTS_CAPABILITY);
  }

  /** Opens the transcript of the sound or video `asset`. */
  async open(asset: string, name: string): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    try {
      const item = libraryItemId((await conn.rest.media(asset)).asset);
      if (session.conn !== conn) return;
      if (!item) {
        conn.pushNotice("warning", `“${name}” isn't in the media library: only files there can have a transcript`, "transcript");
        return;
      }
      if (!shell.closeDialogs()) return;
      this.sound = { item, name };
      shell.showTranscript = true;
    } catch (e) {
      conn.pushNotice("error", errorText(e), "transcript");
    }
  }
}

export const transcripts = new Transcripts();
