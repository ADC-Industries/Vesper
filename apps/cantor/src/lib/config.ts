/**
 * Product naming lives here and only here. "Vesper" is the product family: the server is
 * Vesper, and Vesper Cantor (the sound desk) is a family of its own programs; this one is
 * **Cantor | Live**, the live sound desk's control app (a second program, "Cantor | Studio", is a
 * name only for now). People read "Cantor | Live" everywhere: the header, the window's title, the
 * browser tab and the client name a server shows in its pairings. Identifiers stay "cantor"
 * (`apps/cantor`, the `/cantor` API, the `cantor.` storage prefix, the per-app key `cantor`,
 * the program `vesper-cantor`, the installers' product name "Vesper Cantor": its Debian package
 * `vesper-cantor` and Windows install folder, which the Launcher and updates follow). The
 * family's name and the server's port are the shared client's (`@vesper/client`).
 */
import { FAMILY_NAME } from "@vesper/client";

export { DEFAULT_PORT, FAMILY_NAME, SERVER_NAME } from "@vesper/client";
/** The sound desk's family of programs. */
export const PRODUCT_NAME = `${FAMILY_NAME} Cantor`;
/** This program's name. */
export const APP_NAME = "Cantor | Live";
/** The name the window, the browser tab and the server's pairings show. */
export const APP_FULL_NAME = APP_NAME;

/** Where a site admin approves computers and the server machine shows its pairing code. */
export const ADMIN_APP = `${FAMILY_NAME} Site Manager`;

/** localStorage key prefix (Oriel's is "oriel.", Transept's "transept.": each app keeps its own servers and keys). */
export const STORAGE_PREFIX = "cantor.";

/** Client name sent with `hello` and pairing requests. */
export const CLIENT_NAME = APP_FULL_NAME;
