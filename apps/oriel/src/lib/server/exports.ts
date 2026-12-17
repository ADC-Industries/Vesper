// Exports and printouts (crates/protocol/README.md, "Exports and printouts"): a presentation's
// slides as a PDF or a zip of images, a playlist's order of service as JSON or a PDF. Files come
// back as downloads with their name in Content-Disposition.

import type { CodexBox, OrderOfService, OrderOfServiceQuery, SlideExportFormat } from "$protocol";
import { ApiRequestError, type RestClient } from "@vesper/client";

/** The slide widths offered (720p, 1080p, 4K for a 16:9 canvas). */
export const EXPORT_WIDTHS = [1280, 1920, 3840] as const;
export const DEFAULT_EXPORT_WIDTH = 1920;

/** "1920 × 1080" for a width on a canvas (the canvas's aspect). */
export function sizeLabel(width: number, canvas: { width: number; height: number } | null): string {
  const c = canvas && canvas.width > 0 ? canvas : { width: 1920, height: 1080 };
  return `${width} × ${Math.max(1, Math.round((width * c.height) / c.width))}`;
}

/** The file name of a download: RFC 6266's `filename*=UTF-8''…` first, then `filename="…"`. */
export function fileNameFrom(disposition: string | null, fallback: string): string {
  const cd = disposition ?? "";
  const star = /filename\*=UTF-8''([^;]+)/i.exec(cd)?.[1];
  if (star) {
    try {
      return decodeURIComponent(star.trim());
    } catch {
      /* a broken encoding: the plain name */
    }
  }
  return /filename="?([^";]+)"?/i.exec(cd)?.[1]?.trim() || fallback;
}

/** The query string values of an order of service request. */
export function orderParams(q: OrderOfServiceQuery): Record<string, string> {
  return { lyrics: String(q.lyrics), ccli: String(q.ccli), notes: String(q.notes), paper: q.paper };
}

/** Which order of service a preview is (the playlist and the options it was asked with): a
 * preview is printed only while it still matches what the dialog asks for. */
export function orderKey(playlist: string, q: OrderOfServiceQuery): string {
  return JSON.stringify([playlist, orderParams(q)]);
}

/** Letter where the language's region uses it (the US, Canada, Mexico, the Philippines …), else A4. */
export function defaultPaper(locale: string | undefined): "letter" | "a4" {
  const region = /[-_]([A-Za-z]{2})\b/.exec(locale ?? "")?.[1]?.toUpperCase();
  return region && ["US", "CA", "MX", "PH", "CL", "CO", "VE", "GT", "PR"].includes(region) ? "letter" : "a4";
}

/** A file from the server (no timeout: a long presentation takes a while to render). */
export async function fetchFile(rest: RestClient, path: string, params: Record<string, string | number>, fallback: string): Promise<{ blob: Blob; fileName: string }> {
  let res: Response;
  try {
    res = await fetch(rest.url(path, params, true));
  } catch {
    throw new ApiRequestError("network", "Could not reach the server", 0);
  }
  if (!res.ok) {
    let msg = `HTTP ${res.status}`;
    let code: ApiRequestError["code"] = "internal";
    let codex: CodexBox | null = null;
    try {
      const j = (await res.json()) as { error?: { code?: string; message?: string }; codex?: CodexBox };
      if (j.error?.message) msg = j.error.message;
      if (j.error?.code) code = j.error.code as ApiRequestError["code"];
      // (A show box's `409 codexElsewhere` names the box holding the file.)
      codex = j.codex ?? null;
    } catch {
      /* not JSON */
    }
    throw new ApiRequestError(code, msg, res.status, null, undefined, codex);
  }
  return { blob: await res.blob(), fileName: fileNameFrom(res.headers.get("Content-Disposition"), fallback) };
}

/** A presentation's slides as a PDF or a zip of images. */
export function exportSlides(rest: RestClient, presentation: string, format: SlideExportFormat, width: number) {
  return fetchFile(rest, `/presentations/${encodeURIComponent(presentation)}/export`, { format, w: width }, format === "pdf" ? "Presentation.pdf" : "Presentation.zip");
}

/** A playlist's order of service (JSON). */
export function orderOfService(rest: RestClient, playlist: string, q: OrderOfServiceQuery): Promise<OrderOfService> {
  return rest.get<OrderOfService>(`/playlists/${encodeURIComponent(playlist)}/order-of-service`, orderParams(q));
}

/** A playlist's order of service as a PDF. */
export function orderOfServicePdf(rest: RestClient, playlist: string, q: OrderOfServiceQuery) {
  return fetchFile(rest, `/playlists/${encodeURIComponent(playlist)}/order-of-service.pdf`, orderParams(q), "Order of Service.pdf");
}

/** Saves a blob through the browser's (or the desktop shell's) download. */
export function saveBlob(blob: Blob, fileName: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
