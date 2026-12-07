// Transept's one store of remembered servers, pairing keys and preferences (localStorage,
// "transept.").

import { Credentials } from "@vesper/client";
import { STORAGE_PREFIX } from "./config";

export const creds = new Credentials({ prefix: STORAGE_PREFIX });
