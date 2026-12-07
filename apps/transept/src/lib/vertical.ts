// The vertical version's decisions, pure (unit tested): whether it's made and why not, and a
// scene's layer in it: where the server's centre crop puts it (the same arithmetic as the
// server's `transept::vertical`), or where an admin placed it.

import type { SceneLayer, TranseptResolution, TranseptScene, TranseptStatus, VerticalFrame } from "$protocol";

/** The vertical version's size. */
export const VERTICAL_SIZE = { w: 1080, h: 1920 } as const;

const SIZE: Record<TranseptResolution, [number, number]> = {
  "1280x720": [1280, 720],
  "1920x1080": [1920, 1080],
  "2560x1440": [2560, 1440],
  "3840x2160": [3840, 2160],
  "1080x1920": [1080, 1920],
  "1080x1080": [1080, 1080],
};

/** A program size in pixels. */
export const sizeOf = (r: TranseptResolution): [number, number] => SIZE[r];

/** The vertical version is made now (its pair shows on the Switcher). */
export const verticalOn = (t: Pick<TranseptStatus, "vertical"> | null | undefined): boolean => !!t?.vertical?.running && !!t.vertical.switcher;

/** It follows program: no buses, Cut or Take of its own, and the scenes' vertical framing unused. */
export const verticalFollows = (t: Pick<TranseptStatus, "vertical"> | null | undefined): boolean => (t?.vertical?.mode ?? "follow") === "follow";

/** The modes for Config ▸ Output, with what each means. */
export const VERTICAL_MODES = [
  { value: "follow", label: "Follows program", note: "Program's scenes and transitions, the centre cropped to 9:16. No second operator." },
  { value: "separate", label: "Switched on its own", note: "Its own Preview, Program, Cut and Take; each scene framed for it in the Library." },
] as const;

/** The share of the program's width the tall frame shows, centre-cropped. */
export function windowOf(main: [number, number], mix: [number, number] = [VERTICAL_SIZE.w, VERTICAL_SIZE.h]): number {
  return Math.min(1, mix[0] / mix[1] / (main[0] / main[1]));
}

type Rect = [number, number, number, number];

/** A layer's place and crop in the centre crop of its scene (zero width: outside the tall frame). */
export function defaultFrame(l: Pick<SceneLayer, "id" | "rect" | "crop">, main: [number, number]): VerticalFrame {
  const a = windowOf(main);
  const c0 = (1 - a) / 2;
  const [x, y, w, h] = (l.rect ?? [0, 0, 1, 1]) as Rect;
  const [x0, y0, x1, y1] = (l.crop ?? [0, 0, 1, 1]) as Rect;
  const left = Math.max(x, c0);
  const right = Math.min(x + w, c0 + a);
  const layer = l.id ?? 0;
  if (right <= left || w <= 0) return { layer, rect: [0, y, 0, h], crop: [x0, y0, x1, y1] };
  const span = x1 - x0;
  return {
    layer,
    rect: [(left - c0) / a, y, (right - left) / a, h],
    crop: [x0 + ((left - x) / w) * span, y0, x1 - ((x + w - right) / w) * span, y1],
  };
}

/** A layer's frame in the vertical version: placed by hand, else the centre crop's. */
export function frameOf(scene: Pick<TranseptScene, "vertical">, l: Pick<SceneLayer, "id" | "rect" | "crop">, main: [number, number]): VerticalFrame {
  return scene.vertical?.find((f) => f.layer === l.id) ?? defaultFrame(l, main);
}

/** Whether a layer's frame was placed by hand. */
export const placed = (scene: Pick<TranseptScene, "vertical">, layer: number): boolean => !!scene.vertical?.some((f) => f.layer === layer);

/** The frames with one layer's changed (rounded to 4 places, as the editor shows them). */
export function withFrame(frames: VerticalFrame[] | undefined, f: VerticalFrame): VerticalFrame[] {
  const r = (v: number) => Math.round(v * 10000) / 10000;
  const clean: VerticalFrame = { layer: f.layer, rect: f.rect.map(r) as Rect, crop: f.crop.map(r) as Rect };
  const rest = (frames ?? []).filter((x) => x.layer !== f.layer);
  return [...rest, clean].sort((a, b) => a.layer - b.layer);
}

/** The frames without one layer's (it goes back to the centre crop). */
export const withoutFrame = (frames: VerticalFrame[] | undefined, layer: number): VerticalFrame[] => (frames ?? []).filter((x) => x.layer !== layer);

/** Why the vertical toggle can't change now, for its title; null when it can. */
export function verticalBlocked(opts: { canEdit: boolean; resolution: TranseptResolution; busy: boolean }): string | null {
  if (!opts.canEdit) return "Only a site admin changes the output";
  if (opts.resolution === "1080x1920" || opts.resolution === "1080x1080") return "A vertical or square program has no vertical version";
  if (opts.busy) return "Locked while live or recording";
  return null;
}
