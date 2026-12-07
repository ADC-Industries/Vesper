// The Switcher page's requests (operators): the buses, the transition, fade to black and the
// cameras. Each answer is applied to the status at once (the `transeptChanged` event follows);
// a failure is a toast in the server's words.

import type {
  CameraMove,
  FadeToBlack,
  PutBus,
  PutTranseptCamera,
  RecallPreset,
  RenamePreset,
  SwitcherStatus,
  TbarMove,
  TranseptCameraEntry,
  TranseptTransition,
} from "$protocol";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

async function call<T>(what: string, method: string, path: string, body?: unknown): Promise<T | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    const r = await conn.rest.request<T>(method, `/transept${path}`, body);
    return session.conn === conn ? r : null;
  } catch (e) {
    if (session.conn === conn) toasts.error(what, e);
    return null;
  }
}

function applySwitcher(sw: SwitcherStatus | null) {
  const t = session.transept;
  if (sw && t) session.transept = { ...t, switcher: sw };
}

function applyCamera(c: TranseptCameraEntry | null) {
  const t = session.transept;
  if (c && t) session.transept = { ...t, cameras: t.cameras.map((x) => (x.id === c.id ? c : x)) };
}

export async function toPreview(scene: string) {
  applySwitcher(await call<SwitcherStatus>("Couldn't put the scene on preview", "POST", "/preview", { scene } satisfies PutBus));
}

export async function toProgram(scene: string) {
  applySwitcher(await call<SwitcherStatus>("Couldn't put the scene on program", "POST", "/program", { scene } satisfies PutBus));
}

export async function cut() {
  applySwitcher(await call<SwitcherStatus>("Couldn't cut", "POST", "/cut"));
}

export async function take() {
  applySwitcher(await call<SwitcherStatus>("Couldn't take", "POST", "/take"));
}

export async function tbar(position: number, release: boolean) {
  const body: TbarMove = { position: Math.min(1, Math.max(0, position)), release };
  applySwitcher(await call<SwitcherStatus>("The T-bar didn't move", "POST", "/tbar", body));
}

export async function fadeToBlack(on: boolean) {
  applySwitcher(await call<SwitcherStatus>(on ? "Couldn't fade to black" : "Couldn't fade up from black", "POST", "/ftb", { on } satisfies FadeToBlack));
}

export async function setTransition(t: TranseptTransition) {
  const r = await call<TranseptTransition>("Couldn't change the transition", "PUT", "/transition", t);
  const s = session.transept;
  if (r && s?.switcher) session.transept = { ...s, switcher: { ...s.switcher, transition: r } };
}

const cam = (id: string) => `/cameras/${encodeURIComponent(id)}`;

export async function moveCamera(id: string, move: CameraMove) {
  applyCamera(await call<TranseptCameraEntry>("The camera didn't move", "POST", `${cam(id)}/move`, move));
}

export async function recallPreset(id: string, n: number) {
  applyCamera(await call<TranseptCameraEntry>(`Couldn't recall preset ${n}`, "POST", `${cam(id)}/presets/${n}/recall`, {} satisfies RecallPreset));
}

export async function storePreset(id: string, n: number): Promise<boolean> {
  const c = await call<TranseptCameraEntry>(`Couldn't store preset ${n}`, "POST", `${cam(id)}/presets/${n}/store`);
  applyCamera(c);
  return c !== null;
}

export async function renamePreset(id: string, n: number, name: string): Promise<boolean> {
  const c = await call<TranseptCameraEntry>(`Couldn't rename preset ${n}`, "PUT", `${cam(id)}/presets/${n}`, { name } satisfies RenamePreset);
  applyCamera(c);
  return c !== null;
}

// Config ▸ Cameras (admins).

/** Adds (`id` null) or changes a camera; throws the server's error (the form shows `field` on its field). */
export async function saveCamera(id: string | null, body: PutTranseptCamera): Promise<TranseptCameraEntry | null> {
  const conn = session.conn;
  if (!conn) return null;
  const c = await conn.rest.request<TranseptCameraEntry>(id ? "PUT" : "POST", id ? `/transept${cam(id)}` : "/transept/cameras", body);
  const t = session.transept;
  if (session.conn === conn && t) {
    session.transept = { ...t, cameras: t.cameras.some((x) => x.id === c.id) ? t.cameras.map((x) => (x.id === c.id ? c : x)) : [...t.cameras, c] };
  }
  return c;
}

/** Removes a camera (and its scene); a failure is a toast. */
export async function removeCamera(id: string, name: string): Promise<boolean> {
  const conn = session.conn;
  if (!conn) return false;
  try {
    await conn.rest.request<void>("DELETE", `/transept${cam(id)}`);
  } catch (e) {
    if (session.conn === conn) toasts.error(`Couldn't remove ${name}`, e);
    return false;
  }
  const t = session.transept;
  if (session.conn === conn && t) session.transept = { ...t, cameras: t.cameras.filter((x) => x.id !== id), scenes: t.scenes.filter((s) => s.camera !== id) };
  return true;
}
