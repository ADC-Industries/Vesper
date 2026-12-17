// Preview copies (crates/protocol/README.md, "Preview copies"): the Codex's media library makes a
// small copy of each video (at most 540 lines, about 1.5 Mb/s) for looking at it. The Library's
// media item plays it whenever there is one: Oriel always reaches media over the network (it is
// never on the box's disk), so the small copy starts sooner, seeks faster and loads the box less
// than the original; on a show box whose original hasn't come yet it is the only way to look.
// Outputs always play the original. Plain TypeScript, unit tested.

import type { MediaAsset, PreviewCopies } from "$protocol";

/** The library item a media asset is, when it is one (only those have preview copies). */
export function libraryItemId(asset: Pick<MediaAsset, "location">): string | null {
  const loc = asset.location;
  return loc?.type === "library" ? loc.id : null;
}

/** What the Library plays to look at a video. */
export type VideoSource = { src: string; copy: boolean };

/**
 * The preview copy when the Codex said it has one (`hasCopy`), else the original; `null` while
 * the answer is awaited (`hasCopy` null, so playing doesn't start on the original and jump) or
 * when there is neither.
 */
export function videoSource(original: string | null, preview: string | null, hasCopy: boolean | null): VideoSource | null {
  if (preview && hasCopy === null) return null;
  if (preview && hasCopy) return { src: preview, copy: true };
  return original ? { src: original, copy: false } : null;
}

/** How long the Library waits for the answer about a preview copy before it plays the original. */
export const PREVIEW_ASK_MS = 4000;

/** Whether the Codex has a preview copy at `url`: a `HEAD` answering 2xx (`404`: none yet; any
 *  other answer, no answer, or none within `timeoutMs`: none to play, so Play takes the original). */
export async function hasPreviewCopy(url: string, f: typeof fetch = fetch, signal?: AbortSignal, timeoutMs = PREVIEW_ASK_MS): Promise<boolean> {
  const ctl = new AbortController();
  const stop = () => ctl.abort();
  if (signal?.aborted) stop();
  signal?.addEventListener("abort", stop, { once: true });
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<boolean>((resolve) => {
    timer = setTimeout(() => {
      stop();
      resolve(false);
    }, timeoutMs);
  });
  const asked = f(url, { method: "HEAD", signal: ctl.signal }).then(
    (r) => r.ok,
    () => false,
  );
  try {
    return await Promise.race([asked, late]);
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener("abort", stop);
  }
}

/** Bytes for people ("1.2 GB", "340 MB"). */
export function formatBytes(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  if (n >= 1e3) return `${Math.round(n / 1e3)} kB`;
  return `${n} B`;
}

/** What Settings ▸ Media shows of the preview copies: the state, where they are set instead, or
 *  what went wrong. */
export type CopiesShown = { st: PreviewCopies | null; elsewhere: string | null; problem: string | null };

/** What Settings ▸ Media shows after asking: the answer; the Codex box's name (the setting is
 *  there); or the problem, the last answer dropped so it isn't shown as the state now. */
export function copiesShown(r: { st: PreviewCopies } | { elsewhere: string } | { problem: string }): CopiesShown {
  if ("st" in r) return { st: r.st, elsewhere: null, problem: null };
  if ("elsewhere" in r) return { st: null, elsewhere: r.elsewhere, problem: null };
  return { st: null, elsewhere: null, problem: r.problem };
}

/** The maker's state in a line for Settings ▸ Media, and whether it is a problem. */
export function makerLine(p: PreviewCopies): { text: string; problem: boolean } {
  const space = p.copies ? `${p.copies === 1 ? "1 copy" : `${p.copies} copies`}, ${formatBytes(p.bytes)}` : "no copies yet";
  if (p.maker === "waiting") {
    const missing = /ffprobe/.test(p.error ?? "") ? "ffprobe" : /ffmpeg/.test(p.error ?? "") ? "ffmpeg" : null;
    const what = missing ? `FFmpeg's ${missing} program isn't on this box` : "a program it needs is missing";
    return { text: `Not making copies: ${what}. Install FFmpeg (or Vesper's package, which brings it) and they start within a minute.${p.error ? ` (${p.error})` : ""}`, problem: true };
  }
  if (p.maker === "working") return { text: `Making copies: at most ${p.height} lines, about ${(p.kbps / 1000).toFixed(1)} Mb/s · ${space}`, problem: false };
  return { text: `Off: no new copies are made · ${space}`, problem: false };
}
