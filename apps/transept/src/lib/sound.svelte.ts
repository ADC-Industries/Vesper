// The stream mix's requests (`/api/v1/transept/sound…`): faders, mutes and solos
// (operators), the sources in the mix and the vertical version's desk bus and the output limiter (admins). While Cantor
// mixes the stream, the faders move the desk (`desk:N`, the stream bus as the master). Each answer is applied to the status at once
// (`transeptChanged` follows); a failure is a toast in the server's words. The meters
// (`transeptSoundLevels`) are kept here for the strip.

import type { OutputLimiter, PatchTranseptSoundLevel, PutTranseptSoundSource, TranseptSoundLevel, TranseptStreamMix } from "$protocol";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

class Sound {
  /** The newest meters, by source ID (`master`, `monitor` too); empty until some come. */
  levels = $state.raw<Map<string, TranseptSoundLevel>>(new Map());
  busy = $state(false);

  /** Keeps `levels` from `conn`'s events until the returned function is called. */
  listen(conn: NonNullable<typeof session.conn>): () => void {
    const off = conn.onTranseptSoundLevels((l) => {
      if (session.conn === conn) this.levels = new Map(l.map((x) => [x.id, x]));
    });
    return () => {
      off();
      this.levels = new Map();
    };
  }

  private apply(mix: TranseptStreamMix | null) {
    const t = session.transept;
    if (mix && t) session.transept = { ...t, streamMix: mix };
  }

  /** A source's (`id`) or the master's (`null`) fader, mute or solo. */
  async level(id: string | null, patch: PatchTranseptSoundLevel): Promise<void> {
    const conn = session.conn;
    if (!conn) return;
    const path = id === null ? "/transept/sound/master" : `/transept/sound/sources/${encodeURIComponent(id)}`;
    try {
      const mix = await conn.rest.request<TranseptStreamMix>("PATCH", path, patch);
      if (session.conn === conn) this.apply(mix);
    } catch (e) {
      if (session.conn === conn) toasts.error("The stream mix didn't change", e);
    }
  }

  /** The desk bus the vertical version takes while Cantor mixes the stream (admins; `null`: the default). */
  async verticalBus(bus: string | null): Promise<void> {
    const conn = session.conn;
    if (!conn || this.busy) return;
    this.busy = true;
    try {
      const mix = await conn.rest.request<TranseptStreamMix>("PUT", "/transept/sound/cantor-vertical-bus", { bus });
      if (session.conn === conn) this.apply(mix);
    } catch (e) {
      if (session.conn === conn) toasts.error("The vertical version's sound didn't change", e);
    } finally {
      this.busy = false;
    }
  }

  /** The limiter on Transept's own outputs (admins). */
  async outputLimiter(limiter: OutputLimiter): Promise<void> {
    const conn = session.conn;
    if (!conn || this.busy) return;
    this.busy = true;
    try {
      const mix = await conn.rest.request<TranseptStreamMix>("PUT", "/transept/sound/output-limiter", limiter);
      if (session.conn === conn) this.apply(mix);
    } catch (e) {
      if (session.conn === conn) toasts.error("The output limiter didn't change", e);
    } finally {
      this.busy = false;
    }
  }

  /** The sources in the mix (admins); true when the server took them. */
  async sources(sources: PutTranseptSoundSource[]): Promise<boolean> {
    const conn = session.conn;
    if (!conn || this.busy) return false;
    this.busy = true;
    try {
      const mix = await conn.rest.request<TranseptStreamMix>("PUT", "/transept/sound/sources", { sources });
      if (session.conn !== conn) return false;
      this.apply(mix);
      return true;
    } catch (e) {
      if (session.conn === conn) toasts.error("Couldn't change the stream's sources", e);
      return false;
    } finally {
      this.busy = false;
    }
  }
}

export const sound = new Sound();
