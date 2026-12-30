// The pages' state through Svelte's context (`provideSite` / `useSite`): the pages know neither
// the connection nor the app around them, so a test (or another program) gives them its own.
// What the state itself needs of its app is a `SiteHost` (`@vesper/client/site`).

import { getContext, setContext } from "svelte";
import type { SitePageState } from "./sitePage.svelte";
import type { PasswordReset } from "./passwordReset.svelte";
import type { UpdatesState } from "./updatesPage.svelte";
import type { DisplaysState } from "../displays/displays.svelte";
import type { CollectionsState } from "../pages/collections/collections.svelte";
import type { PageId } from "../../shell/nav";

/** What the pages read: the site's state, the updates, the display machines, the collections,
 *  and how to open another page. */
export interface SiteContext {
  page: SitePageState;
  updates: UpdatesState;
  displays: DisplaysState;
  collections: CollectionsState;
  /** A forgotten admin password's reset (on the server's own PC). */
  reset: PasswordReset;
  go: (page: PageId) => void;
}

const KEY = Symbol("site");

/** Gives the pages below this component their state. */
export function provideSite(c: SiteContext): void {
  setContext(KEY, c);
}

/** The site state the pages read (from the nearest `provideSite`). */
export function useSite(): SiteContext {
  const c = getContext<SiteContext | undefined>(KEY);
  if (!c) throw new Error("useSite: no provideSite above this component");
  return c;
}
