/**
 * Product naming lives here and only here. "Vesper" is the product family and this app is Vesper
 * Site Manager: it looks after a Vesper site (its machines, PCs, access, Codex, backups and
 * updates). The window title uses the short `APP_NAME`; the browser tab and the client name use
 * `APP_FULL_NAME`. The family's name and the server's port are the shared client's
 * (`@vesper/client`).
 */
import { FAMILY_NAME } from "@vesper/client";

export { DEFAULT_PORT, FAMILY_NAME, SERVER_NAME } from "@vesper/client";
export const APP_NAME = "Site Manager";
export const APP_FULL_NAME = `${FAMILY_NAME} ${APP_NAME}`;

/** localStorage key prefix (each app keeps its own servers and keys). */
export const STORAGE_PREFIX = "site-manager.";

/** The URL scheme of the app's links (`link.ts`). */
export const LINK_SCHEME = "vesper-site-manager";
