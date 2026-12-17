// Scene thumbnails drawn by the engine (`GET /api/v1/transept/scenes/{id}/thumbnail`, capability
// `transeptThumbs`), for a scene the multiview doesn't show live (its layout leaves it out, or
// the video's `inputs` stream isn't there). Asked again every few seconds while the thumbnail
// is on screen (the server keeps one per scene, so many windows cost the engine no more), and
// soon after the scene changes, once a run of edits settles. Also the multiview's layouts
// (`PUT /api/v1/transept/multiview`, admins), which decide which scenes have live tiles.

import type { MultiviewLayout, SceneLayer, TranseptScene } from "$protocol";

/** How often a thumbnail on screen is asked for again (the server draws at most every 3 s). */
export const THUMB_POLL_MS = 3000;
/** How long after a scene's last change its thumbnail is asked for again. */
export const THUMB_SETTLE_MS = 600;

/** What a scene's picture follows besides its inputs: its layers and the global layers over it (none over a camera's own scene). */
export function sceneLook(scene: Pick<TranseptScene, "layers" | "camera">, globals: readonly SceneLayer[]): string {
  return JSON.stringify([scene.layers, scene.camera ? [] : globals]);
}

/** The thumbnail's REST path (the client adds the `token`). */
export function thumbPath(sceneId: string): string {
  return `/transept/scenes/${encodeURIComponent(sceneId)}/thumbnail`;
}

/** What {@link ThumbFetcher} uses (tests give their own). */
export interface ThumbIo {
  fetch(url: string, init: RequestInit): Promise<Response>;
  objectUrl(b: Blob): string;
  revoke(url: string): void;
}

const realIo: ThumbIo = {
  fetch: (url, init) => fetch(url, init),
  objectUrl: (b) => URL.createObjectURL(b),
  revoke: (u) => URL.revokeObjectURL(u),
};

/**
 * A scene's thumbnail fetched with its `ETag`: asked again with `If-None-Match`, so an
 * unchanged picture costs a `304` and no JPEG (over a slow link too), shown from a blob URL.
 */
export class ThumbFetcher {
  /** The picture to show (`null`: none yet, or it can't be had). */
  url: string | null = null;
  private etag: string | null = null;

  constructor(private readonly io: ThumbIo = realIo) {}

  /** Asks for it again: `"new"` a new picture in {@link url}, `"same"` unchanged, `"none"` none to be had (cleared). */
  async load(src: string, headers: Record<string, string> = {}): Promise<"new" | "same" | "none"> {
    const h: Record<string, string> = { ...headers };
    if (this.etag && this.url) h["If-None-Match"] = this.etag;
    let res: Response;
    try {
      // (`no-store`: the browser's cache never answers for the server, the 304 comes here.)
      res = await this.io.fetch(src, { headers: h, cache: "no-store" });
    } catch {
      return this.clear();
    }
    if (res.status === 304 && this.url) return "same";
    if (!res.ok) return this.clear();
    let blob: Blob;
    try {
      blob = await res.blob();
    } catch {
      return this.clear();
    }
    const next = this.io.objectUrl(blob);
    if (this.url) this.io.revoke(this.url);
    this.url = next;
    this.etag = res.headers.get("ETag");
    return "new";
  }

  /** Forgets the picture (its blob URL let go). */
  clear(): "none" {
    if (this.url) this.io.revoke(this.url);
    this.url = null;
    this.etag = null;
    return "none";
  }
}

export interface Timers {
  set(f: () => void, ms: number): unknown;
  clear(h: unknown): void;
}

const realTimers: Timers = {
  set: (f, ms) => setTimeout(f, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

/**
 * Says when to ask for a thumbnail again: at once when it comes on screen, every
 * {@link THUMB_POLL_MS} while it stays there, {@link THUMB_SETTLE_MS} after the scene's last
 * change; never while it is off screen.
 */
export class ThumbPoller {
  private timer: unknown = null;
  private shown = false;
  private version = 0;

  constructor(
    private readonly ask: (version: number) => void,
    private readonly timers: Timers = realTimers,
  ) {}

  /** On screen (and the window visible) or not. */
  visible(on: boolean) {
    if (on === this.shown) return;
    this.shown = on;
    this.cancel();
    if (on) this.fire();
  }

  /** The scene changed: asked again once the changes settle. */
  changed() {
    if (!this.shown) return;
    this.schedule(THUMB_SETTLE_MS);
  }

  stop() {
    this.shown = false;
    this.cancel();
  }

  private fire() {
    this.version += 1;
    this.ask(this.version);
    this.schedule(THUMB_POLL_MS);
  }

  private schedule(ms: number) {
    this.cancel();
    this.timer = this.timers.set(() => {
      this.timer = null;
      if (this.shown) this.fire();
    }, ms);
  }

  private cancel() {
    if (this.timer !== null) this.timers.clear(this.timer);
    this.timer = null;
  }
}

// ---------------------------------------------------------------- the multiview's layout

/** The layouts for Config ▸ Output, with what each shows below preview and program (`boxes`: the drawing's small tiles). */
export const MULTIVIEW_LAYOUTS: readonly { value: MultiviewLayout; label: string; note: string; boxes: number }[] = [
  { value: "all", label: "Everything", note: "Every camera, input and scene below Preview and Program.", boxes: 8 },
  { value: "scenes", label: "Scenes", note: "Only the scenes, in their order: bigger live thumbnails of what you switch.", boxes: 4 },
  { value: "cameras", label: "Cameras", note: "Only the cameras. Scenes show a picture drawn every few seconds.", boxes: 3 },
  { value: "buses", label: "Preview and Program", note: "Lightest on the computer. Every scene shows a picture drawn every few seconds.", boxes: 0 },
];

/** A layout's label (the default's when unknown). */
export function layoutLabel(l: MultiviewLayout | undefined): string {
  return (MULTIVIEW_LAYOUTS.find((x) => x.value === l) ?? MULTIVIEW_LAYOUTS[0]!).label;
}

/** Puts a radio group's ticks back on `value` (a choice the server refused stays unticked: the browser ticked it at the click). */
export function checkOnly(radios: Iterable<{ value: string; checked: boolean }>, value: string): void {
  for (const r of radios) r.checked = r.value === value;
}
