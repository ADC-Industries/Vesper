// Oriel's one store of remembered servers, pairing keys and UI preferences (localStorage),
// shared by the connection and the state modules.

import { Credentials } from "@vesper/client";
import { LEGACY_STORAGE_PREFIX, STORAGE_PREFIX } from "../config";

export const creds = new Credentials({ prefix: STORAGE_PREFIX, legacyPrefix: LEGACY_STORAGE_PREFIX });
