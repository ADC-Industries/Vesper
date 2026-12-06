// The Edit menu's clipboard for whole slides, playlist items and library presentations (the
// slide editor's objects have their own, `editState`'s). One per app: a slide copied in the
// Show page pastes in the Edit page's slide list and back; a presentation copied in a library
// pastes into a playlist as an item. Plain data, unit tested.

import type { PlaylistItem, Slide } from "$protocol";

export type ListClip =
  | { kind: "slides"; slides: Slide[] }
  | { kind: "items"; items: ItemCopy[] }
  | { kind: "presentations"; presentations: { id: string; name: string }[] };

/** A copied playlist item: what it is, its own name (a rename) and whether it is enabled. */
export type ItemCopy = Pick<PlaylistItem, "name" | "enabled" | "kind">;

/** A playlist item (as listed) for the clipboard: a deep copy of the stored item, without its
 * ID. A Cut and Paste moves an item, so its rename and disabled state go with it. */
export function itemCopy(it: { name?: string | null; enabled: boolean; kind: PlaylistItem["kind"] }): ItemCopy {
  // JSON: the listed item may be a state proxy, which structuredClone refuses.
  const copy: ItemCopy = { kind: JSON.parse(JSON.stringify(it.kind)) as PlaylistItem["kind"], enabled: it.enabled };
  if (it.name) copy.name = it.name;
  return copy;
}

class ListClipboard {
  /** Raw (not a deep proxy): what was copied stays plain data, cloned when pasted. */
  clip = $state.raw<ListClip | null>(null);
}

export const listClipboard = new ListClipboard();

/**
 * A copy of a slide for pasting: a fresh slide ID, fresh element IDs (and every reference to
 * them: builds, a second-language text, "element has text" conditions) and fresh action IDs,
 * as the server's own duplicate does. IDs are UUIDs, so replacing them as whole JSON strings
 * can't touch anything else.
 */
export function slideCopy(slide: Slide, newId: () => string): Slide {
  const map = new Map<string, string>();
  for (const e of slide.elements ?? []) map.set(e.id, newId());
  let json = JSON.stringify(slide);
  for (const [from, to] of map) json = json.split(JSON.stringify(from)).join(JSON.stringify(to));
  const copy = JSON.parse(json) as Slide;
  copy.id = newId();
  copy.actions = (copy.actions ?? []).map((a) => ({ ...a, id: newId() }));
  if (!slide.actions) delete copy.actions;
  return copy;
}

/** A playlist item to add from the clipboard (a fresh item ID). */
export function itemsFromClip(clip: ListClip, newId: () => string): PlaylistItem[] {
  if (clip.kind === "items") return clip.items.map((it) => ({ ...structuredClone(it), id: newId() }));
  if (clip.kind === "presentations") return clip.presentations.map((p) => ({ id: newId(), kind: { type: "presentation", presentation: { id: p.id, name: p.name } } }));
  return [];
}
