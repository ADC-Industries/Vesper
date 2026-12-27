// How the media of the open playlist's items stand on the server (`GET /playlists/{id}/media`).
// Opening a playlist asks for its media before the rest of what is still to come; while some are
// on their way it is read again every 2 s, and otherwise when the media here change.

import type { PlaylistMedia } from "$protocol";
import { arriving } from "../pages/show/arrivals";
import { changes } from "./events";
import { session } from "./session.svelte";

const AGAIN_MS = 2000;

class PlaylistMediaState {
  private st = $state.raw<{ id: string; media: PlaylistMedia } | null>(null);
  private turn = 0;

  /** The open playlist's media (null: not read yet). */
  get media(): PlaylistMedia | null {
    return this.st && this.st.id === session.playlistId ? this.st.media : null;
  }

  /** Follows playlist `id` (an effect of the playlist's list): what it returns stops it. */
  follow(id: string): () => void {
    const turn = ++this.turn;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = async (first: boolean) => {
      clearTimeout(timer);
      const conn = session.conn;
      if (!conn) return;
      let media: PlaylistMedia | null = null;
      try {
        media = await (first ? conn.rest.playlistMediaFirst(id) : conn.rest.playlistMedia(id));
      } catch {
        // The playlist is gone, or the server is away: read again when something changes.
      }
      if (turn !== this.turn || session.conn !== conn) return;
      if (media) this.st = { id, media };
      clearTimeout(timer);
      if (arriving(media)) timer = setTimeout(() => void read(false), AGAIN_MS);
    };
    void read(true);
    const offs = [
      changes.on("codexChanged", (e) => {
        if (e.parts.includes("media")) void read(false);
      }),
      changes.on("documentChanged", (e) => {
        // (Something was added to it: its media come first too.)
        if (e.kind === "playlistNode" && e.id === id) void read(true);
      }),
    ];
    return () => {
      this.turn++;
      clearTimeout(timer);
      offs.forEach((off) => off());
    };
  }
}

export const playlistMedia = new PlaylistMediaState();
