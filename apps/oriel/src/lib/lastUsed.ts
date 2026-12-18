// "Last used" between list loads. The server notes when a presentation, playlist or media file
// goes live (`lastUsedAt` in the lists), but a list loaded earlier doesn't hear of it. The live state
// every client receives says what is live now, so the client stamps what newly went live
// with its own clock, as the server does, until the next load brings the server's time.

import type { LayerStates, PlaylistContext } from "$protocol";

/** The live state's part that says what is live (a `ShowState` fits). */
export interface LiveParts {
  layers: Pick<LayerStates, "slide" | "announcements"> & Partial<Pick<LayerStates, "media" | "foreground" | "audio">>;
  audio?: { playlist: PlaylistContext | null } | null;
}

/** What the server counts as used while it is live: the slide and announcements layers'
 * presentations, the playlists those slides were triggered from, the audio layer's playlist,
 * and the media, slide-media (foreground) and audio layers' media files. Sorted, without
 * repeats, so equal sets compare equal. */
export function liveUseIds(st: LiveParts | null | undefined): string[] {
  if (!st) return [];
  const ids = new Set<string>();
  for (const l of [st.layers.slide, st.layers.announcements]) {
    if (!l) continue;
    ids.add(l.presentation);
    if (l.playlist) ids.add(l.playlist.playlist);
  }
  if (st.audio?.playlist) ids.add(st.audio.playlist.playlist);
  for (const m of [st.layers.media, st.layers.foreground, st.layers.audio]) if (m) ids.add(m.asset);
  return [...ids].sort();
}

/** `now` in the server's form (RFC 3339 UTC, whole seconds). */
export function stampOf(now: Date): string {
  return now.toISOString().replace(/\.\d+Z$/, "Z");
}

/**
 * The uses seen here since connecting. Feed it every state's `liveUseIds` with `observe`: an id
 * that was not live in the previous state is stamped `now`. The first state, and the first
 * after `null` (no state: not connected yet, or reconnecting), only records what is live: the
 * server counted that itself, maybe while this client wasn't listening. Immutable stamps, so a
 * Svelte `$state.raw` holder re-renders on change.
 */
export class LiveUses {
  private live: Set<string> | null = null;
  stamps: ReadonlyMap<string, string> = new Map();

  /** Whether any id was stamped. */
  observe(ids: readonly string[] | null, now: string): boolean {
    const prev = this.live;
    this.live = ids ? new Set(ids) : null;
    if (!ids) return false;
    if (!prev) return false;
    const fresh = ids.filter((id) => !prev.has(id));
    if (!fresh.length) return false;
    const next = new Map(this.stamps);
    for (const id of fresh) next.set(id, now);
    this.stamps = next;
    return true;
  }

  /** The later of the server's `lastUsedAt` and this client's stamp. */
  at(id: string, server: string | null | undefined): string | undefined {
    const mine = this.stamps.get(id);
    if (!mine) return server ?? undefined;
    if (!server) return mine;
    return Date.parse(mine) >= Date.parse(server) ? mine : server;
  }
}
