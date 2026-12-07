// The Library's requests (`/api/v1/transept/…`, protocol README "Inputs, scenes and layers"):
// inputs, scenes, global layers and showing and hiding layers. Each answer is applied to the
// status at once (the `transeptChanged` event follows). Saves throw the server's error (the
// form puts `field` on its field); quick actions (show, hide, remove, duplicate) toast it.

import type {
  LayerVisible,
  PutTitleText,
  PutTranseptInput,
  PutTranseptScene,
  SceneLayer,
  SceneOrder,
  TranseptInputEntry,
  TranseptScene,
  TranseptStatus,
} from "$protocol";
import type { Connection } from "@vesper/client";
import { session } from "./session.svelte";
import { toasts } from "./toasts.svelte";

const enc = encodeURIComponent;

function patch(conn: Connection, f: (t: TranseptStatus) => TranseptStatus) {
  const t = session.transept;
  if (session.conn === conn && t) session.transept = f(t);
}

const upsert = <T extends { id?: unknown }>(list: readonly T[], x: T): T[] => (list.some((y) => y.id === x.id) ? list.map((y) => (y.id === x.id ? x : y)) : [...list, x]);

/** Runs a request; a failure is a toast in the server's words (null then). */
async function quiet<T>(what: string, fn: (conn: Connection) => Promise<T>): Promise<T | null> {
  const conn = session.conn;
  if (!conn) return null;
  try {
    return await fn(conn);
  } catch (e) {
    if (session.conn === conn) toasts.error(what, e);
    return null;
  }
}

function need(): Connection {
  const conn = session.conn;
  if (!conn) throw new Error("Not connected");
  return conn;
}

// ---------------------------------------------------------------- inputs

/** Adds (`id` null) or changes an input; throws the server's error. */
export async function saveInput(id: string | null, body: PutTranseptInput): Promise<TranseptInputEntry> {
  const conn = need();
  const i = await conn.rest.request<TranseptInputEntry>(id ? "PUT" : "POST", id ? `/transept/inputs/${enc(id)}` : "/transept/inputs", body);
  patch(conn, (t) => ({ ...t, inputs: upsert(t.inputs, i) }));
  return i;
}

/** Removes an input; throws the server's error (`409`: a layer, a global layer or the luma wipe uses it, named). */
export async function removeInput(id: string): Promise<void> {
  const conn = need();
  await conn.rest.request<void>("DELETE", `/transept/inputs/${enc(id)}`);
  patch(conn, (t) => ({ ...t, inputs: t.inputs.filter((x) => x.id !== id) }));
}

/** A title's lines, live (operators); throws the server's error. */
export async function setTitleText(id: string, body: PutTitleText): Promise<TranseptInputEntry> {
  const conn = need();
  const i = await conn.rest.request<TranseptInputEntry>("PUT", `/transept/inputs/${enc(id)}/text`, body);
  patch(conn, (t) => ({ ...t, inputs: upsert(t.inputs, i) }));
  return i;
}

/** The font families titles can use (empty when they can't be read). */
export async function fonts(): Promise<string[]> {
  const conn = session.conn;
  if (!conn) return [];
  try {
    return await conn.rest.get<string[]>("/transept/fonts");
  } catch {
    return [];
  }
}

// ---------------------------------------------------------------- scenes

/** Makes (`id` null) or saves a scene; throws the server's error (`field`: `layers[n].rect`…). */
export async function saveScene(id: string | null, body: PutTranseptScene): Promise<TranseptScene> {
  const conn = need();
  const s = await conn.rest.request<TranseptScene>(id ? "PUT" : "POST", id ? `/transept/scenes/${enc(id)}` : "/transept/scenes", body);
  patch(conn, (t) => ({ ...t, scenes: upsert(t.scenes, s) }));
  return s;
}

/** Deletes a scene; throws the server's error (`409`: a camera's own scene, or one another scene shows). */
export async function deleteScene(id: string): Promise<void> {
  const conn = need();
  await conn.rest.request<void>("DELETE", `/transept/scenes/${enc(id)}`);
  patch(conn, (t) => ({ ...t, scenes: t.scenes.filter((x) => x.id !== id) }));
}

export async function duplicateScene(id: string, name: string): Promise<TranseptScene | null> {
  return quiet(`Couldn't duplicate ${name}`, async (conn) => {
    const s = await conn.rest.request<TranseptScene>("POST", `/transept/scenes/${enc(id)}/duplicate`);
    patch(conn, (t) => ({ ...t, scenes: upsert(t.scenes, s) }));
    return s;
  });
}

/** Every scene's ID in the new order (shown at once; put back if the server refuses). */
export async function orderScenes(ids: string[]): Promise<boolean> {
  const conn = session.conn;
  const before = session.transept?.scenes;
  if (!conn || !before) return false;
  patch(conn, (t) => ({ ...t, scenes: ids.map((id) => t.scenes.find((s) => s.id === id)).filter((s): s is TranseptScene => !!s) }));
  const r = await quiet("Couldn't reorder the scenes", async (c) => {
    const scenes = await c.rest.request<TranseptScene[]>("PUT", "/transept/scene-order", { scenes: ids } satisfies SceneOrder);
    patch(c, (t) => ({ ...t, scenes }));
    return true;
  });
  if (!r) patch(conn, (t) => ({ ...t, scenes: before }));
  return r === true;
}

/** A scene's layer shown or hidden (operators), fading over its `fade`. */
export async function layerVisible(scene: string, layer: number, on: boolean): Promise<boolean> {
  const r = await quiet(on ? "Couldn't show the layer" : "Couldn't hide the layer", async (conn) => {
    const s = await conn.rest.request<TranseptScene>("POST", `/transept/scenes/${enc(scene)}/layers/${layer}/visible`, { on } satisfies LayerVisible);
    patch(conn, (t) => ({ ...t, scenes: upsert(t.scenes, s) }));
    return true;
  });
  return r === true;
}

// ---------------------------------------------------------------- global layers

/** Adds (`id` null) or changes a global layer; throws the server's error. */
export async function saveGlobal(id: number | null, layer: SceneLayer): Promise<SceneLayer> {
  const conn = need();
  const g = await conn.rest.request<SceneLayer>(id ? "PUT" : "POST", id ? `/transept/global-layers/${id}` : "/transept/global-layers", layer);
  patch(conn, (t) => ({ ...t, globalLayers: upsert(t.globalLayers, g) }));
  return g;
}

/** Adds a global layer; a failure (8 already, a scene with no room) is a toast. */
export async function addGlobal(layer: SceneLayer): Promise<SceneLayer | null> {
  return quiet("Couldn't add the global layer", () => saveGlobal(null, layer));
}

export async function removeGlobal(id: number, name: string): Promise<boolean> {
  const r = await quiet(`Couldn't remove ${name}`, async (conn) => {
    await conn.rest.request<void>("DELETE", `/transept/global-layers/${id}`);
    patch(conn, (t) => ({ ...t, globalLayers: t.globalLayers.filter((x) => x.id !== id) }));
    return true;
  });
  return r === true;
}

/** A global layer shown or hidden in every scene (operators). */
export async function globalVisible(id: number, on: boolean): Promise<boolean> {
  const r = await quiet(on ? "Couldn't show the global layer" : "Couldn't hide the global layer", async (conn) => {
    const g = await conn.rest.request<SceneLayer>("POST", `/transept/global-layers/${id}/visible`, { on } satisfies LayerVisible);
    patch(conn, (t) => ({ ...t, globalLayers: upsert(t.globalLayers, g) }));
    return true;
  });
  return r === true;
}
