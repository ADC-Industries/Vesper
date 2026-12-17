// "Add font…" in the font pickers: the picked font files go into the media library through the
// uploads (the Uploads tray shows them); every render box takes them in.

import { libraryPage } from "../state/library.svelte";
import { session } from "../state/session.svelte";
import { fontFiles } from "./fonts";

/** Uploads the font files picked in `input` (then empties it). */
export function addFontsFrom(input: HTMLInputElement) {
  const files = fontFiles(Array.from(input.files ?? []));
  input.value = "";
  if (!files.length) {
    session.conn?.pushNotice("warning", "Pick font files (.ttf, .otf, .ttc).", "add-font");
    return;
  }
  if (!libraryPage.importFonts(files)) session.conn?.pushNotice("warning", "Fonts can be added once a collection of the Codex is shown.", "add-font");
}
