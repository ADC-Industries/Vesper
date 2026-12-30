// What the Show page's sections do: trigger and select slides, disable them, media cues, the
// slide menu, a song item's arrangement and moving playlists in the tree. Edits go through the
// session's editor (undo), and the changed document is refetched for the sections at once.

import type { PlaylistItemDetail, PlaylistItemRef, PresentationOp, Slide } from "$protocol";
import type { EditTarget } from "../../shell/editTargets.svelte";
import { listClipboard, slideCopy } from "../../edit/listClipboard.svelte";
import type { GridSlide } from "../../model";
import type { DragPayload, DropHandlers } from "../../dnd.svelte";
import type { MenuItem } from "../../shell/menu";
import { uuid } from "../../edit/ids";
import type { UndoEntry } from "../../edit/undo";
import { session } from "../../state/session.svelte";
import { shell } from "../../state/shell.svelte";
import { showView } from "../../state/show.svelte";
import { presCache } from "./presCache.svelte";
import type { MediaCue, ShowSection } from "./sections";

type PresSection = Extract<ShowSection, { type: "presentation" }>;

/** The playlist item a section's triggers carry (none for a library section). */
export function itemRef(sec: PresSection): PlaylistItemRef | null {
  const pl = session.playlist;
  return sec.itemId && pl ? { playlist: pl.id, item: sec.itemId } : null;
}

export function slideKey(sec: ShowSection, slideId: string): string {
  return `${sec.key}|${slideId}`;
}

/** One occurrence of a slide in its section (selection, `data-key`): the slide key and its
 *  place in the play order (`-`: a slide the arrangement leaves out). */
export function occurrenceKey(sec: ShowSection, slideId: string, step: number | null | undefined): string {
  return `${slideKey(sec, slideId)}#${step ?? "-"}`;
}

/** Makes the section the active one (Edit and Reflow open its presentation). */
export function activate(sec: PresSection) {
  const ref = itemRef(sec);
  const open = session.open;
  if (open && open.presentation.id === sec.presentationId && open.playlistItem?.item === ref?.item) {
    showView.selectedItemId = ref?.item ?? null;
    return;
  }
  void session.openPresentation(sec.presentationId, ref);
}

/** Selects an item of the open playlist, opens its presentation and scrolls the centre to it. */
export function selectItem(it: PlaylistItemDetail) {
  const pl = session.playlist;
  if (!pl) return;
  showView.listSource = "playlist";
  showView.selectedItemId = it.id;
  showView.selectedPresentationId = null;
  if (it.kind.type === "presentation" && it.presentation) void session.openPresentation(it.presentation.id, { playlist: pl.id, item: it.id });
  else if (it.kind.type !== "header") session.open = null;
  // After the centre switched to the playlist (when it showed a library item).
  setTimeout(() => document.querySelector(`[data-section="item:${CSS.escape(it.id)}"]`)?.scrollIntoView({ block: "start", behavior: "smooth" }));
}

/** A click on a slide (at `step` in the play order: that occurrence of a repeated slide):
 *  select it, and show it unless it is disabled. */
export function clickSlide(sec: PresSection, s: GridSlide, step: number | null = null) {
  showView.selectedSlide = occurrenceKey(sec, s.id, step);
  activate(sec);
  if (!s.enabled) return;
  const ref = itemRef(sec);
  void session.run({
    type: "triggerSlide",
    presentation: sec.presentationId,
    slide: s.id,
    ...(ref ? { playlistItem: ref } : {}),
    ...(step !== null ? { step } : {}),
  });
}

async function editPresentation(id: string, label: string, ops: Parameters<NonNullable<typeof session.editor>["editPresentation"]>[2]) {
  const r = await session.edit(label, (e) => e.editPresentation(id, label, ops));
  if (r === null) return;
  await presCache.refresh(id);
  if (session.open?.presentation.id === id) void session.reopen();
}

/** Right-click: disabled ↔ enabled (`setSlide {enabled}`). */
export function toggleDisabled(sec: PresSection, s: GridSlide, step: number | null = null) {
  showView.selectedSlide = occurrenceKey(sec, s.id, step);
  return editPresentation(sec.presentationId, s.enabled ? "Disable Slide" : "Enable Slide", [{ type: "setSlide", slide: s.id, enabled: !s.enabled }]);
}

/** A media bin item dropped on a slide becomes a media action (a media cue). */
export function addMediaCue(presentationId: string, slideId: string, media: { id: string; name: string }) {
  return editPresentation(presentationId, "Add Media Cue", [
    { type: "addSlideAction", slide: slideId, action: { id: uuid(), name: media.name, kind: { type: "media", asset: media.id } } },
  ]);
}

export function removeMediaCue(presentationId: string, slideId: string, cue: MediaCue) {
  return editPresentation(presentationId, "Remove Media Cue", [{ type: "removeSlideAction", slide: slideId, action: cue.action }]);
}

/** The song's arrangement for this playlist item (`null`: the presentation's own). */
export async function setArrangement(itemId: string, arrangement: string | null) {
  const pl = session.playlist;
  if (!pl) return;
  const r = await session.edit("Arrangement", (e) => e.editPlaylist(pl.id, "Arrangement", [{ type: "setItem", item: itemId, arrangement }]));
  if (r !== null) await session.selectPlaylist(pl.id, true);
}

/** The slide menu ("…", Shift+F10, the menu key). */
export function slideMenu(sec: PresSection, s: GridSlide, cues: MediaCue[], x: number, y: number, step: number | null = null) {
  showView.selectedSlide = occurrenceKey(sec, s.id, step);
  const item = (id: string, label: string, run: () => void, more: Partial<Extract<MenuItem, { type: "item" }>> = {}): MenuItem => ({ type: "item", id, label, run, ...more });
  const open = (mode: "edit" | "reflow") => {
    void session.openPresentation(sec.presentationId, itemRef(sec)).then(() => shell.setMode(mode));
  };
  const items: MenuItem[] = [
    item("show", "Show", () => clickSlide(sec, s, step), { disabled: !s.enabled, title: s.enabled ? undefined : "Enable the slide to show it" }),
    item("toggle", s.enabled ? "Disable Slide" : "Enable Slide", () => void toggleDisabled(sec, s, step), { shortcut: "Right-click" }),
  ];
  if (cues.length) {
    items.push({ type: "separator" });
    for (const c of cues) items.push(item(`cue-${c.action}`, `Remove Media Cue “${c.name}”`, () => void removeMediaCue(sec.presentationId, s.id, c)));
  }
  items.push({ type: "separator" }, item("edit", "Edit Slides", () => open("edit")), item("reflow", "Open in Reflow", () => open("reflow")));
  shell.popover = null;
  shell.contextMenu = { x, y, items };
}

/** Moves a playlist or folder in the tree (`PUT /playlists/{id}`), with undo. */
export async function moveNode(id: string, from: { parent: string | null; after: string | null }, to: { parent: string | null; after: string | null }) {
  const conn = session.conn;
  const editor = session.editor;
  if (!conn || !editor) return;
  const put = (p: { parent: string | null; after: string | null }) => conn.rest.updatePlaylist(id, { parent: p.parent, after: p.after });
  const entry = (a: typeof from, b: typeof from): UndoEntry => ({
    label: "Move",
    run: async () => {
      await put(a);
      return entry(b, a);
    },
  });
  const ok = await session.edit("Move", async () => {
    await put(to);
    return true;
  });
  if (!ok) return;
  editor.undo.push(entry(from, to));
  if (to.parent) showView.expandedFolders[to.parent] = true;
  session.playlistTree = (await conn.rest.playlists().catch(() => null)) ?? session.playlistTree;
}

/** A media bin item dropped on a slide (`<section key>|<slide id>`): its presentation is in the
 *  section key (a library section) or the playlist item. */
export function dropMediaOnSlide(target: string, p: DragPayload) {
  if (p.kind !== "media") return;
  const bar = target.indexOf("|");
  const sec = target.slice(0, bar);
  const slide = target.slice(bar + 1);
  if (bar < 0 || !slide) return;
  const presentation = sec.startsWith("lib:")
    ? sec.slice(4)
    : session.playlist?.items.find((i) => `item:${i.id}` === sec && i.kind.type === "presentation")?.presentation?.id;
  if (presentation) void addMediaCue(presentation, slide, p);
}

/** The media bin's drag handlers: its items drop on slides only. */
export const mediaDrops: DropHandlers = {
  onPlaylist: () => {},
  onList: () => {},
  onSpring: () => {},
  onSlide: dropMediaOnSlide,
};

/** The section and slide of the Show page's selected slide (`showView.selectedSlide`). */
export function selectedShowSlide(sections: readonly ShowSection[], selected: string | null): { sec: PresSection; slideId: string } | null {
  if (!selected) return null;
  const hash = selected.lastIndexOf("#");
  const key = hash >= 0 ? selected.slice(0, hash) : selected;
  const bar = key.lastIndexOf("|");
  if (bar < 0) return null;
  const secKey = key.slice(0, bar);
  const sec = sections.find((s): s is PresSection => s.type === "presentation" && s.key === secKey);
  return sec ? { sec, slideId: key.slice(bar + 1) } : null;
}

/**
 * The Show page's slides as the Edit menu's target (`shell/editTargets`): the selected slide
 * can be copied, cut, duplicated and deleted (after a question: this is the operator's view),
 * and copied slides pasted after it. Edits are undoable like the slide menu's.
 */
export function showSlidesTarget(sections: () => readonly ShowSection[]): EditTarget {
  const where = () => {
    const at = selectedShowSlide(sections(), showView.selectedSlide);
    if (!at) return null;
    const doc = presCache.docs.get(at.sec.presentationId)?.presentation;
    const section = doc?.sections?.find((x) => (x.slides ?? []).some((s) => s.id === at.slideId));
    const slide = section?.slides?.find((s) => s.id === at.slideId);
    if (!doc || !section || !slide) return null;
    const count = (doc.sections ?? []).reduce((n, x) => n + (x.slides?.length ?? 0), 0);
    return { ...at, doc, section, slide, count };
  };
  return {
    name: "slides",
    can(cmd) {
      const w = where();
      switch (cmd) {
        case "copy":
        case "duplicate":
          return !!w;
        case "cut":
        case "delete":
          return !!w && w.count > 1;
        case "paste":
          return !!w && listClipboard.clip?.kind === "slides";
        case "selectAll":
          return false;
      }
    },
    async run(cmd) {
      const w = where();
      if (!w) return;
      const id = w.sec.presentationId;
      const name = w.slide.label?.text || "this slide";
      switch (cmd) {
        case "copy":
        case "cut":
          listClipboard.clip = { kind: "slides", slides: [JSON.parse(JSON.stringify(w.slide)) as Slide] };
          if (cmd === "cut") await editPresentation(id, "Cut Slide", [{ type: "deleteSlide", slide: w.slideId }]);
          return;
        case "duplicate":
          return editPresentation(id, "Duplicate Slide", [{ type: "duplicateSlide", slide: w.slideId }]);
        case "delete":
          if (!(await shell.confirm("Delete Slide", `Delete “${name}” from “${w.sec.name}”? Undo brings it back.`))) return;
          return editPresentation(id, "Delete Slide", [{ type: "deleteSlide", slide: w.slideId }]);
        case "paste": {
          const clip = listClipboard.clip;
          if (clip?.kind !== "slides") return;
          let after = w.slideId;
          const ops: PresentationOp[] = [];
          for (const s of clip.slides) {
            const slide = slideCopy(s, uuid);
            ops.push({ type: "addSlide", section: w.section.id, after, slide });
            after = slide.id;
          }
          return editPresentation(id, ops.length > 1 ? "Paste Slides" : "Paste Slide", ops);
        }
      }
    },
  };
}
