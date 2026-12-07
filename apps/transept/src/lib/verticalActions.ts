// The vertical version's requests: turning it on or off (admins), its buses, cut, take and
// transition (operators), a scene's vertical framing (admins). Each answer is applied to the
// status at once (the `transeptChanged` event follows); a failure is a toast in the server's
// words, except a refused toggle (409: locked while live or recording), which is the Config
// page's lock banner.

import type { PutBus, PutTranseptVertical, PutVerticalFraming, TranseptScene, TranseptTransition, VerticalFrame, VerticalMode, VerticalStatus } from "$protocol";
import { ApiRequestError } from "@vesper/client";
import { lockMessage } from "./format";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

async function call<T>(what: string, method: string, path: string, body?: unknown, on409?: (text: string) => void): Promise<T | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    const r = await conn.rest.request<T>(method, `/transept${path}`, body);
    return session.conn === conn ? r : null;
  } catch (e) {
    if (session.conn !== conn) return null;
    if (on409 && e instanceof ApiRequestError && e.status === 409) on409(lockMessage(e.message));
    else toasts.error(what, e);
    return null;
  }
}

function apply(v: VerticalStatus | null) {
  const t = session.transept;
  if (v && t) session.transept = { ...t, vertical: v };
}

/** Turns the vertical version on or off (and sets its mode); true when the server took it. `onLock` gets a 409's words. */
export async function setVertical(enabled: boolean, onLock?: (text: string) => void, mode?: VerticalMode): Promise<boolean> {
  const body: PutTranseptVertical = { enabled, ...(mode ? { mode } : {}) };
  const v = await call<VerticalStatus>(enabled ? "Couldn't make the vertical version" : "Couldn't stop the vertical version", "PUT", "/vertical", body, onLock);
  apply(v);
  return !!v;
}

export async function verticalPreview(scene: string) {
  apply(await call<VerticalStatus>("Couldn't put the scene on the vertical preview", "POST", "/vertical/preview", { scene } satisfies PutBus));
}

export async function verticalProgram(scene: string) {
  apply(await call<VerticalStatus>("Couldn't put the scene on the vertical program", "POST", "/vertical/program", { scene } satisfies PutBus));
}

export async function verticalCut() {
  apply(await call<VerticalStatus>("Couldn't cut the vertical version", "POST", "/vertical/cut"));
}

export async function verticalTake() {
  apply(await call<VerticalStatus>("Couldn't take the vertical version", "POST", "/vertical/take"));
}

export async function setVerticalTransition(tr: TranseptTransition) {
  const r = await call<TranseptTransition>("Couldn't change the vertical transition", "PUT", "/vertical/transition", tr);
  const t = session.transept;
  if (r && t) session.transept = { ...t, vertical: { ...t.vertical, transition: r, switcher: t.vertical.switcher && { ...t.vertical.switcher, transition: r } } };
}

/** Saves a scene's vertical framing (empty or null: all centre-cropped); the scene, or null. */
export async function setFraming(scene: string, layers: VerticalFrame[] | null): Promise<TranseptScene | null> {
  const body: PutVerticalFraming = layers && layers.length ? { layers } : {};
  const s = await call<TranseptScene>("Couldn't save the vertical framing", "PUT", `/scenes/${encodeURIComponent(scene)}/vertical`, body);
  const t = session.transept;
  if (s && t) session.transept = { ...t, scenes: t.scenes.map((x) => (x.id === s.id ? s : x)) };
  return s;
}
