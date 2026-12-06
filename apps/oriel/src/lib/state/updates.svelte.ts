// Oriel's Site ▸ Updates state: the shared one (site/updatesPage.svelte.ts) over Oriel's main
// connection.

import { UpdatesState } from "../site/updatesPage.svelte";
import { orielSiteHost, sitePage } from "./site.svelte";

export { UPDATES_POLL_MS } from "../site/updatesPage.svelte";

export const updatesPage = new UpdatesState(orielSiteHost, sitePage);
