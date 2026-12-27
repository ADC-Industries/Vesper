// What actions can act on, from the app's state (the Add Action menu's submenus, the action
// editors' pickers, the names in summaries): timers, messages, props, looks, clear groups,
// stage themes, macros, media playlists (bins), audio playlists, video and audio inputs, stream
// targets.
// `wantChoices` loads the lists other pages keep (video inputs, stream targets) once.

import { flattenBins, mediaState } from "../state/media.svelte";
import { session } from "../state/session.svelte";
import { showDocsState } from "../state/showDocs.svelte";
import { sourcesState } from "../state/sources.svelte";
import { audioInputsState } from "../state/audioInputs.svelte";
import { stageState } from "../state/stage.svelte";
import { streaming } from "../state/streaming.svelte";
import { timersState } from "../state/timers.svelte";
import { audioPlaylists } from "../pages/show/audio";
import type { ActionChoices, ActionNames, Choice } from "./actions";

const ch = (l: { id: string; name?: string | null }[]): Choice[] => l.map((x) => ({ id: x.id, ...(x.name ? { name: x.name } : {}) }));

/** The current choices. */
export function currentChoices(): ActionChoices {
  return {
    timers: ch(timersState.timerDocs),
    messages: ch(showDocsState.messageDocs),
    props: ch(showDocsState.propDocs),
    looks: ch(session.looks),
    clearGroups: ch(session.clearGroups),
    stageLayouts: ch(stageState.stageLayoutDocs),
    macros: ch(session.macros),
    mediaBins: ch(flattenBins(mediaState.mediaBins).filter((b): b is typeof b & { id: string } => b.browser !== "audio" && !!b.id)),
    audioPlaylists: audioPlaylists(session.playlistTree).map((p) => ({ id: p.id, name: p.label })),
    videoInputs: ch(sourcesState.inputs),
    audioInputs: ch(audioInputsState.list),
    streamTargets: ch(streaming.settings?.targets ?? []),
  };
}

/** Names by ID, for summaries. */
export function currentNames(c: ActionChoices = currentChoices()): ActionNames {
  const m = (l: Choice[], fallback: string) => new Map(l.map((x) => [x.id, x.name || fallback]));
  return {
    timers: m(c.timers, "Timer"),
    messages: m(c.messages, "Message"),
    props: m(c.props, "Prop"),
    looks: m(c.looks, "Look"),
    clearGroups: m(c.clearGroups, "Clear Group"),
    stageLayouts: m(c.stageLayouts, "Stage theme"),
    macros: m(c.macros, "Macro"),
    mediaBins: m(c.mediaBins, "Media playlist"),
    audioPlaylists: m(c.audioPlaylists, "Audio playlist"),
    videoInputs: m(c.videoInputs, "Video input"),
    audioInputs: m(c.audioInputs, "Audio input"),
    streamTargets: m(c.streamTargets, "Target"),
  };
}

let wanted: unknown = null;
/** Loads the lists only other pages load (video inputs, stream targets, stage themes), once
 *  per connection (their own pages keep them fresh). */
export function wantChoices() {
  if (!session.conn || wanted === session.conn) return;
  wanted = session.conn;
  void sourcesState.loadInputs().catch(() => {});
  audioInputsState.ensure();
  if (streaming.available) void streaming.loadSettings().catch(() => {});
  if (!stageState.stageLayoutDocs.length) void stageState.load().catch(() => {});
}
