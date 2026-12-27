// Oriel's one store of remembered servers, pairing keys and UI preferences (localStorage),
// shared by the connection and the state modules.

import { Credentials } from "@vesper/client";
import { STORAGE_PREFIX } from "../config";

export const creds = new Credentials({ prefix: STORAGE_PREFIX });
