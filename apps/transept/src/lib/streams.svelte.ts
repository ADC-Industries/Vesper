// Transept's streams and recording (Svelte 5 runes): the settings (`GET /transept/streams`:
// destinations, recording settings, the folder and the encoder), the status (`GET
// …/streams/status`, kept current by `transeptStreamsChanged`) and the recordings list, read
// again at every (re)connect; and the requests: going live and stopping, recording, pausing
// (operators), destinations and recording settings (admins). Failures of the switcher's buttons
// are toasts; the Config forms get the server's error to show on the field.
// `attach` is called by the main view while a connection with `transeptStreams` is open.

import type {
  PutTranseptDestination,
  TranseptDestination,
  TranseptGoLive,
  TranseptPause,
  TranseptRecordingFile,
  TranseptRecordingSettings,
  TranseptStreamsSettings,
  TranseptStreamsStatus,
} from "$protocol";
import type { Connection } from "@vesper/client";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

class Streams {
  settings = $state.raw<TranseptStreamsSettings | null>(null);
  status = $state.raw<TranseptStreamsStatus | null>(null);
  recordings = $state.raw<TranseptRecordingFile[] | null>(null);
  /** A request under way (the buttons wait). */
  busy = $state(false);
  private conn: Connection | null = null;

  /** Something streams or records: the program format can't change. */
  get live(): boolean {
    return this.status?.busy ?? false;
  }

  /** Follows `conn`'s streams; the returned function stops. */
  attach(conn: Connection): () => void {
    this.conn = conn;
    const offs = [
      conn.onTranseptStreamsChanged((s) => {
        if (this.conn === conn) this.status = s;
      }),
      conn.onSynced(() => void this.read(conn)),
    ];
    void this.read(conn);
    return () => {
      for (const o of offs) o();
      if (this.conn === conn) {
        this.conn = null;
        this.settings = null;
        this.status = null;
        this.recordings = null;
      }
    };
  }

  /** Reads the settings and the status. */
  async read(conn = this.conn) {
    if (!conn) return;
    try {
      const [settings, status] = await Promise.all([
        conn.rest.get<TranseptStreamsSettings>("/transept/streams"),
        conn.rest.get<TranseptStreamsStatus>("/transept/streams/status"),
      ]);
      if (this.conn !== conn) return;
      this.settings = settings;
      this.status = status;
    } catch {
      /* offline, or an older server: the panel says it can't read them */
    }
  }

  /** Reads the recordings folder's files (Config ▸ Recording). */
  async readRecordings() {
    const conn = this.conn;
    if (!conn) return;
    try {
      const r = await conn.rest.get<TranseptRecordingFile[]>("/transept/recordings");
      if (this.conn === conn) this.recordings = r;
    } catch (e) {
      if (this.conn === conn) toasts.error("Couldn't list the recordings", e);
    }
  }

  // ---- the switcher's buttons (operators): a failure is a toast

  private async act(what: string, path: string, body?: unknown): Promise<boolean> {
    const conn = this.conn;
    if (!conn || this.busy) return false;
    this.busy = true;
    try {
      const s = await conn.rest.request<TranseptStreamsStatus>("POST", path, body);
      if (this.conn === conn) this.status = s;
      return true;
    } catch (e) {
      if (this.conn === conn) toasts.error(what, e);
      return false;
    } finally {
      this.busy = false;
    }
  }

  goLive(destinations: string[]) {
    return this.act("Couldn't go live", "/transept/streams/live", { destinations } satisfies TranseptGoLive);
  }

  /** Stops those destinations (absent: every one live). */
  stop(destinations?: string[]) {
    return this.act("Couldn't stop the stream", "/transept/streams/stop", (destinations ? { destinations } : {}) satisfies TranseptGoLive);
  }

  startRecording() {
    return this.act("Couldn't start recording", "/transept/recording/start");
  }

  stopRecording() {
    return this.act("Couldn't stop the recording", "/transept/recording/stop");
  }

  pause(paused: boolean) {
    return this.act(paused ? "Couldn't pause the recording" : "Couldn't resume the recording", "/transept/recording/pause", { paused } satisfies TranseptPause);
  }

  // ---- Config (admins): errors are thrown for the form to show

  /** Adds (`id` null) or changes a destination; throws the server's error. */
  async saveDestination(id: string | null, body: PutTranseptDestination): Promise<TranseptDestination | null> {
    const conn = this.conn;
    if (!conn) return null;
    const d = await conn.rest.request<TranseptDestination>(
      id ? "PUT" : "POST",
      id ? `/transept/streams/destinations/${encodeURIComponent(id)}` : "/transept/streams/destinations",
      body,
    );
    const s = this.settings;
    if (this.conn === conn && s) {
      const has = s.destinations.some((x) => x.id === d.id);
      this.settings = { ...s, destinations: has ? s.destinations.map((x) => (x.id === d.id ? d : x)) : [...s.destinations, d] };
    }
    return d;
  }

  /** Removes a destination; a failure is a toast. */
  async removeDestination(d: TranseptDestination): Promise<boolean> {
    const conn = this.conn;
    if (!conn) return false;
    try {
      await conn.rest.request<void>("DELETE", `/transept/streams/destinations/${encodeURIComponent(d.id)}`);
    } catch (e) {
      if (this.conn === conn) toasts.error(`Couldn't remove ${d.name}`, e);
      return false;
    }
    const s = this.settings;
    if (this.conn === conn && s) this.settings = { ...s, destinations: s.destinations.filter((x) => x.id !== d.id) };
    return true;
  }

  /** Saves the recording settings (from the next recording); throws the server's error. */
  async saveRecording(r: TranseptRecordingSettings): Promise<boolean> {
    const conn = this.conn;
    if (!conn) return false;
    const s = await conn.rest.request<TranseptStreamsSettings>("PUT", "/transept/recording/settings", r);
    if (this.conn !== conn) return false;
    this.settings = s;
    // The disk's numbers follow the settings.
    void conn.rest
      .get<TranseptStreamsStatus>("/transept/streams/status")
      .then((st) => this.conn === conn && (this.status = st))
      .catch(() => {});
    return true;
  }
}

export const streams = new Streams();

/** Whether this server has streams (`transeptStreams`). */
export const hasStreams = (): boolean => session.server?.capabilities.includes("transeptStreams") ?? false;
