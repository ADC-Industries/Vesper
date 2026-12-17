// Campuses: sharing media between campuses (Settings ▸ Campuses) and whether a playlist's media
// are on each box ("media ready" on the playlist). The sharing status is polled every 3 s while
// Settings ▸ Campuses is open; a playlist's readiness every 10 s while it is shown. On a show box
// the Codex box answers (`409 codexElsewhere`): `elsewhere` names it and the playlist shows no
// mark. What it holds belongs to the connection it came from.

import type { AttachSharedSet, LibrarySharing, LibrarySharingSettings, MediaReadiness } from "$protocol";
import { ApiRequestError, errorText } from "@vesper/client";
import { CampusesClient } from "../server/campuses";
import { session } from "./session.svelte";
import { libraryPage } from "./library.svelte";
import { sitePage, siteState } from "./site.svelte";

const SHARING_POLL_MS = 3000;
const READY_POLL_MS = 10000;

type Conn = typeof session.conn;

class CampusesState {
  private st = $state.raw<{ conn: Conn; v: LibrarySharing | null; elsewhere: string | null; error: string | null }>({ conn: null, v: null, elsewhere: null, error: null });
  private rd = $state.raw<{ conn: Conn; playlist: string | null; v: MediaReadiness | null }>({ conn: null, playlist: null, v: null });
  busy = $state(false);
  private watchers = 0;
  private timer: ReturnType<typeof setInterval> | null = null;

  /** The settings and status, for the current connection only. */
  get sharing(): LibrarySharing | null {
    return this.st.conn === session.conn ? this.st.v : null;
  }
  /** On a show box: the Codex box, where sharing is set. */
  get elsewhere(): string | null {
    return this.st.conn === session.conn ? this.st.elsewhere : null;
  }
  /** Why the status can't be read (an older server, the server away). */
  get error(): string | null {
    return this.st.conn === session.conn ? this.st.error : null;
  }

  private client(): CampusesClient | null {
    const conn = session.conn;
    return conn && siteState.has("codex") ? new CampusesClient(conn.rest) : null;
  }

  /** Polls the sharing status while the returned function hasn't been called. */
  watch(): () => void {
    this.watchers++;
    if (this.watchers === 1) {
      void this.refresh();
      void libraryPage.loadCollections();
      this.timer = setInterval(() => void this.refresh(), SHARING_POLL_MS);
    }
    let done = false;
    return () => {
      if (done) return;
      done = true;
      this.watchers--;
      if (this.watchers === 0 && this.timer) {
        clearInterval(this.timer);
        this.timer = null;
      }
    };
  }

  async refresh(): Promise<void> {
    const conn = session.conn;
    const c = this.client();
    if (!c) return;
    try {
      const v = await c.sharing();
      if (session.conn !== conn) return;
      this.st = { conn, v, elsewhere: null, error: null };
    } catch (e) {
      if (session.conn !== conn) return;
      if (e instanceof ApiRequestError && e.code === "codexElsewhere") {
        this.st = { conn, v: null, elsewhere: e.codex?.name ?? "the site's Codex box", error: null };
      } else {
        this.st = { conn, v: this.st.conn === conn ? this.st.v : null, elsewhere: null, error: errorText(e) };
      }
    }
  }

  /** Saves the settings (admins: on a locked site this asks to unlock admin or sign in). */
  save = async (s: LibrarySharingSettings): Promise<boolean> => {
    const conn = session.conn;
    const c = this.client();
    if (!c || this.busy) return false;
    this.busy = true;
    try {
      const v = await sitePage.admin("Saving the campuses settings", () => c.setSharing(s));
      if (v === undefined || session.conn !== conn) return false;
      this.st = { conn, v, elsewhere: null, error: null };
      return true;
    } finally {
      this.busy = false;
    }
  };

  /** Attaches a collection another campus shares (to a new collection when `collection` is left out). */
  attach = async (body: AttachSharedSet): Promise<boolean> => {
    const conn = session.conn;
    const c = this.client();
    if (!c || this.busy) return false;
    this.busy = true;
    try {
      const v = await sitePage.admin("Taking a collection from another campus", () => c.attach(body));
      if (v === undefined || session.conn !== conn) return false;
      this.st = { conn, v, elsewhere: null, error: null };
      void libraryPage.loadCollections();
      return true;
    } finally {
      this.busy = false;
    }
  };

  /** A playlist's readiness, for the current connection and that playlist only. */
  readyOf(playlist: string): MediaReadiness | null {
    return this.rd.conn === session.conn && this.rd.playlist === playlist ? this.rd.v : null;
  }

  private async loadReady(playlist: string): Promise<void> {
    const conn = session.conn;
    const c = this.client();
    if (!c) return;
    try {
      const v = await c.ready({ playlist });
      if (session.conn !== conn) return;
      this.rd = { conn, playlist, v };
    } catch {
      // (A show box, an older server, a playlist just deleted: no mark.)
      if (session.conn === conn && this.rd.playlist === playlist) this.rd = { conn, playlist, v: null };
    }
  }

  /** Polls a playlist's readiness while the returned function hasn't been called. */
  watchReady(playlist: string): () => void {
    void this.loadReady(playlist);
    const t = setInterval(() => void this.loadReady(playlist), READY_POLL_MS);
    return () => clearInterval(t);
  }

  /** "Fetch now": the playlist's media copied to every box, in the background. */
  fetchNow = async (playlist: string): Promise<void> => {
    const conn = session.conn;
    const c = this.client();
    if (!c) return;
    try {
      const r = await c.fetchNow({ playlist, items: [] });
      if (session.conn !== conn) return;
      const n = r.fetching + r.boxes;
      conn?.pushNotice("info", n ? "Fetching the playlist's media in the background." : "Nothing to fetch: every box has these media or is copying them.", "campuses:fetch");
      await this.loadReady(playlist);
    } catch (e) {
      if (session.conn === conn) conn?.pushNotice("error", errorText(e));
    }
  };
}

export const campuses = new CampusesState();
