/**
 * Product naming lives here and only here. "Vesper" is the product family: the server is
 * Vesper and this control app is Vesper Oriel. Window title and first menu use the short
 * `APP_NAME`; the About box, the browser tab and the client name use `APP_FULL_NAME`. The family's
 * name and the server's port are the shared client's (`@vesper/client`).
 */
import { FAMILY_NAME } from "@vesper/client";

export { DEFAULT_PORT, FAMILY_NAME, SERVER_NAME } from "@vesper/client";
export const APP_NAME = "Oriel";
export const APP_FULL_NAME = `${FAMILY_NAME} ${APP_NAME}`;

/** localStorage key prefix. */
export const STORAGE_PREFIX = "oriel.";

/** The prefix used before the rename; keys found under it are moved to `STORAGE_PREFIX`.
 * TODO: drop one release after the rename. */
export const LEGACY_STORAGE_PREFIX = "stage.";

/** Client name sent with `hello` and pairing requests. */
export const CLIENT_NAME = APP_FULL_NAME;
