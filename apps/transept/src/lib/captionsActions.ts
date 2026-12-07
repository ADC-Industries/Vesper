// Captions' requests: the Switcher's (operators: on and off, a typed line; a failure is a toast in
// the server's words) and Config ▸ Captions' setup (admins; throws so the section shows the
// server's error on its field). Each answer is applied to the status at once (the
// `transeptChanged` event follows).

import type { PutTranseptCaptionsOn, TranseptCaptionLine, TranseptCaptions, TranseptCaptionsStatus } from "$protocol";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

function apply(c: TranseptCaptionsStatus | null) {
  const t = session.transept;
  if (c && t) session.transept = { ...t, captions: c };
}

async function call(what: string, method: string, path: string, body: unknown): Promise<TranseptCaptionsStatus | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    const r = await conn.rest.request<TranseptCaptionsStatus>(method, `/transept/captions${path}`, body);
    if (session.conn !== conn) return null;
    apply(r);
    return r;
  } catch (e) {
    if (session.conn === conn) toasts.error(what, e);
    return null;
  }
}

/** Turns captions on or off. */
export function setOn(on: boolean) {
  return call(on ? "Couldn't turn captions on" : "Couldn't turn captions off", "PUT", "/on", { on } satisfies PutTranseptCaptionsOn);
}

/** Sends a typed line now. */
export function typeLine(text: string) {
  return call("Couldn't send the caption", "POST", "/line", { text } satisfies TranseptCaptionLine);
}

/** Saves the setup (admins); throws the server's error. */
export async function saveSetup(body: TranseptCaptions): Promise<TranseptCaptionsStatus | null> {
  const conn = session.conn;
  if (!conn) return null;
  const r = await conn.rest.request<TranseptCaptionsStatus>("PUT", "/transept/captions", body);
  if (session.conn === conn) apply(r);
  return r;
}
