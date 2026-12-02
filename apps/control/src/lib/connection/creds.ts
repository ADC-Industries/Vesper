// The one store of remembered servers, pairing keys and UI preferences (localStorage), shared
// by the connection and the state modules.

import { Credentials } from "./storage";

export const creds = new Credentials();
