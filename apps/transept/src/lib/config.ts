/**
 * Product naming lives here and only here. "Vesper" is the product family: the server is
 * Vesper and this app is Vesper Transept, the livestream switcher's control app. The window
 * title uses the short `APP_NAME`; the browser tab and the client name use `APP_FULL_NAME`. The
 * family's name and the server's port are the shared client's (`@vesper/client`).
 */
import { FAMILY_NAME } from "@vesper/client";

export { DEFAULT_PORT, FAMILY_NAME, SERVER_NAME } from "@vesper/client";
export const APP_NAME = "Transept";
export const APP_FULL_NAME = `${FAMILY_NAME} ${APP_NAME}`;

/** Where a site admin approves computers and the server machine shows its pairing code. */
export const ADMIN_APP = `${FAMILY_NAME} Site Manager`;

/** localStorage key prefix (Oriel's is "oriel.": each app keeps its own servers and keys). */
export const STORAGE_PREFIX = "transept.";

/** Client name sent with `hello` and pairing requests. */
export const CLIENT_NAME = APP_FULL_NAME;
