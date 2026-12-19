// What the Import menu runs and reads, in one place: the Oriel menu's Import pane and the
// Library's Import button build their items from this (`importItems(importMenuContext())`), so
// the two show the same items with the same reasons and do the same thing.

import { isTauri } from "../tauri";
import { libraryPage } from "../state/library.svelte";
import { packages } from "../state/packages.svelte";
import { importProPresenter } from "../state/ppImport.svelte";
import { shell } from "../state/shell.svelte";
import { slidesImport } from "../state/slidesImport.svelte";
import { session } from "../state/session.svelte";
import { siteState } from "../state/site.svelte";
import { connectionCard } from "../pages/library/logic";
import type { ImportMenuContext } from "./orielMenu";

/** The Import menu's actions. */
export const importActs: ImportMenuContext["act"] = {
  app: (id) => shell.appAction(id),
  importSlides: () => slidesImport.open(),
  importMedia: () => libraryPage.openMediaImport(),
  packages: (w) => (w === "import" ? packages.openImport() : w === "playlist" ? packages.openPlaylist() : packages.openCollection()),
  importProPresenter: (opts) => importProPresenter(opts),
};

/** The Import menu's state (read it in a `$derived`: the package rules and the pages change).
 * `online`: the connection's status (`conn.status`); with the Codex's state it says whether the
 * Library is read only (its connection card), as the Library's own buttons do. */
export function importMenuContext(online: boolean): ImportMenuContext {
  return {
    desktop: isTauri(),
    available: (r) => shell.available(r),
    packageRefusal: { backup: packages.refusal("backup"), import: packages.refusal("import") },
    libraryReadOnly: connectionCard(siteState.codex, online, session.server?.name ?? "the server").readOnly,
    act: importActs,
  };
}
