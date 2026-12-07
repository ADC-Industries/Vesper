// The rundowns' requests: the Switcher's (operators: the active rundown, go to an item, next and
// previous; a failure is a toast in the server's words) and the editor's (admins: make, change,
// duplicate and remove; a change throws so the editor shows the server's error on its field).
// Each answer is applied to the status at once (the `transeptChanged` event follows).

import type { GoToItem, PutActiveRundown, PutTranseptRundown, RundownState, TranseptRundown } from "$protocol";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

function applyState(s: RundownState | null) {
  const t = session.transept;
  if (s && t) session.transept = { ...t, rundown: s };
}

function applyRundown(r: TranseptRundown) {
  const t = session.transept;
  if (!t) return;
  const list = t.rundowns ?? [];
  session.transept = { ...t, rundowns: list.some((x) => x.id === r.id) ? list.map((x) => (x.id === r.id ? r : x)) : [...list, r] };
}

async function step(what: string, method: "PUT" | "POST", path: string, body?: unknown): Promise<RundownState | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    const r = await conn.rest.request<RundownState>(method, `/transept/rundown${path}`, body);
    if (session.conn !== conn) return null;
    applyState(r);
    return r;
  } catch (e) {
    if (session.conn === conn) toasts.error(what, e);
    return null;
  }
}

/** Makes `rundown` the active one (null: none). */
export function setActive(rundown: string | null) {
  return step("Couldn't pick the rundown", "PUT", "", (rundown ? { rundown } : {}) satisfies PutActiveRundown);
}

/** Goes to an item: its scene on preview. */
export function goTo(item: string) {
  return step("Couldn't go to the item", "POST", "/go", { item } satisfies GoToItem);
}

export function next() {
  return step("Couldn't go to the next item", "POST", "/next");
}

export function previous() {
  return step("Couldn't go to the previous item", "POST", "/previous");
}

// The editor (admins).

const path = (id: string) => `/transept/rundowns/${encodeURIComponent(id)}`;

/** Makes (`id` null) or changes a rundown; throws the server's error. */
export async function saveRundown(id: string | null, body: PutTranseptRundown): Promise<TranseptRundown | null> {
  const conn = session.conn;
  if (!conn) return null;
  const r = await conn.rest.request<TranseptRundown>(id ? "PUT" : "POST", id ? path(id) : "/transept/rundowns", body);
  if (session.conn === conn) applyRundown(r);
  return r;
}

/** Copies a rundown; a failure is a toast. */
export async function duplicateRundown(id: string): Promise<TranseptRundown | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    const r = await conn.rest.request<TranseptRundown>("POST", `${path(id)}/duplicate`);
    if (session.conn === conn) applyRundown(r);
    return r;
  } catch (e) {
    if (session.conn === conn) toasts.error("Couldn't duplicate the rundown", e);
    return null;
  }
}

/** Removes a rundown; a failure is a toast. */
export async function removeRundown(id: string, name: string): Promise<boolean> {
  const conn = session.conn;
  if (!conn) return false;
  try {
    await conn.rest.request<void>("DELETE", path(id));
  } catch (e) {
    if (session.conn === conn) toasts.error(`Couldn't remove ${name}`, e);
    return false;
  }
  const t = session.transept;
  if (session.conn === conn && t) {
    session.transept = { ...t, rundowns: (t.rundowns ?? []).filter((r) => r.id !== id), rundown: t.rundown?.rundown === id ? {} : t.rundown };
  }
  return true;
}
