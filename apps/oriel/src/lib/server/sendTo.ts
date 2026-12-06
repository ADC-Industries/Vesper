// File ▸ Send to… (crates/protocol/README.md, "Vesper packages": Send to): a playlist with
// what it uses, from the Codex Oriel is connected to into a collection of another Vesper's
// Codex. Oriel drives it with its own key for each server (the servers don't trust each other):
// it lists the playlist's media (`listOnly`), asks the target which it has (`media/have`),
// makes the package on the source without those files, downloads it and uploads it to the
// target's import, whose preview the collision dialog answers before the apply.
//
// The package passes through Oriel: downloaded as a Blob, then uploaded. Chromium (WebView2 on
// Windows) keeps large Blobs on disk; WebKitGTK (Linux) may hold them in memory, so a playlist
// with many GB of media the target lacks needs that much free memory on Linux. Plain
// TypeScript, unit tested (the transport is injected).

import type { PackageInfo, PackageItemRef, PackagePreview, SiteCodex } from "$protocol";
import type { ListedServer } from "../connectList";
import { PackagesClient } from "./packages";
import { ApiRequestError } from "./rest";

/** A server Send to can send to. */
export interface SendTarget {
  id: string;
  name: string;
  baseUrl: string | null;
  /** Answered just now. */
  online: boolean;
  siteId?: string | null;
  site?: string | null;
}

/** A target remembered (one added with "Another Vesper…"). */
export interface SavedTarget {
  id: string;
  name: string;
  baseUrl: string;
  siteId?: string | null;
}

/** The preference that holds the remembered targets. */
export const REMEMBERED_PREF = "sendTargets";
const MAX_REMEMBERED = 20;

/** The remembered targets in a preference's value (bad entries left out). */
export function readRemembered(raw: string | null): SavedTarget[] {
  if (!raw) return [];
  try {
    const v = JSON.parse(raw) as unknown;
    if (!Array.isArray(v)) return [];
    return v.filter((x): x is SavedTarget => !!x && typeof x.id === "string" && typeof x.name === "string" && typeof x.baseUrl === "string");
  } catch {
    return [];
  }
}

/** `list` with `t` first (once; at most 20). */
export function remember(list: SavedTarget[], t: SavedTarget): SavedTarget[] {
  return [t, ...list.filter((x) => x.id !== t.id)].slice(0, MAX_REMEMBERED);
}

/**
 * The cards: the linked servers found on the network (online) and the remembered ones
 * (online when `answered` has them), each once, by name; and the site's Codexes
 * (`exclude.siteCodexes`: every Vesper keeps its own Codex, the site's are the site server's
 * and those of the boxes showing their own). Left out: `exclude.ids` (the Codex the library
 * is on: the connected server, the Codex box it copies) and the other servers of
 * `exclude.siteId` that aren't one of the site's Codexes (they show the site server's).
 */
export function sendTargets(
  linked: ListedServer[],
  remembered: SavedTarget[],
  answered: ReadonlySet<string>,
  exclude: { ids: (string | null | undefined)[]; siteId?: string | null; siteCodexes?: readonly SiteCodex[] },
): SendTarget[] {
  const skip = new Set(exclude.ids.filter((x): x is string => !!x));
  const codexOf = new Map((exclude.siteCodexes ?? []).map((c) => [c.serverId, c]));
  const sameSite = (id: string, siteId?: string | null) => !!exclude.siteId && siteId === exclude.siteId && !codexOf.has(id);
  const out = new Map<string, SendTarget>();
  for (const s of linked) {
    if (skip.has(s.id) || sameSite(s.id, s.siteId) || out.has(s.id)) continue;
    out.set(s.id, { id: s.id, name: s.name, baseUrl: s.baseUrl, online: !s.remembered || answered.has(s.id), siteId: s.siteId ?? null, site: s.site ?? null });
  }
  for (const r of remembered) {
    if (skip.has(r.id) || sameSite(r.id, r.siteId) || out.has(r.id)) continue;
    out.set(r.id, { id: r.id, name: r.name, baseUrl: r.baseUrl, online: answered.has(r.id), siteId: r.siteId ?? null });
  }
  for (const c of exclude.siteCodexes ?? []) {
    if (skip.has(c.serverId) || out.has(c.serverId)) continue;
    out.set(c.serverId, { id: c.serverId, name: c.name, baseUrl: c.addresses[0] ?? null, online: c.online && c.addresses.length > 0, siteId: exclude.siteId ?? null });
  }
  return [...out.values()].sort((a, b) => Number(b.online) - Number(a.online) || a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
}

/** "10.0.0.5:5555" for a card. */
export function hostOf(baseUrl: string | null): string {
  return baseUrl ? baseUrl.replace(/^https?:\/\//, "") : "no address";
}

/** Moves the package's bytes (download from the source, upload to the target), with progress. */
export interface Transport {
  download(url: string, onProgress: (done: number) => void, signal: AbortSignal): Promise<Blob>;
  /** POSTs `body`; resolves with the parsed JSON answer, rejects with an `ApiRequestError`. */
  upload(url: string, headers: Record<string, string>, body: Blob, onProgress: (done: number) => void, signal: AbortSignal): Promise<unknown>;
}

function aborted(): DOMException {
  return new DOMException("Cancelled", "AbortError");
}

function xhrError(x: XMLHttpRequest): ApiRequestError {
  let parsed: { error?: { code?: string; message?: string; field?: string } } | undefined;
  try {
    parsed = JSON.parse(typeof x.response === "string" ? x.response : (x.responseText ?? "")) as typeof parsed;
  } catch {
    /* not JSON */
  }
  const e = parsed?.error;
  return new ApiRequestError((e?.code ?? "internal") as ApiRequestError["code"], e?.message ?? `HTTP ${x.status}`, x.status, e?.field ?? null);
}

/** The browser's transport: XMLHttpRequest (fetch reports no upload progress). */
export const xhrTransport: Transport = {
  download(url, onProgress, signal) {
    return new Promise((resolve, reject) => {
      const x = new XMLHttpRequest();
      x.open("GET", url);
      x.responseType = "blob";
      x.onprogress = (e) => onProgress(e.loaded);
      x.onload = async () => {
        if (x.status >= 200 && x.status < 300) return resolve(x.response as Blob);
        // (An error's body came as a Blob.)
        let text = "";
        try {
          text = await (x.response as Blob).text();
        } catch {
          /* none */
        }
        reject(xhrError({ status: x.status, response: text, responseText: text } as unknown as XMLHttpRequest));
      };
      x.onerror = () => reject(new ApiRequestError("network", "Could not reach the server", 0));
      x.onabort = () => reject(aborted());
      signal.addEventListener("abort", () => x.abort(), { once: true });
      x.send();
    });
  },
  upload(url, headers, body, onProgress, signal) {
    return new Promise((resolve, reject) => {
      const x = new XMLHttpRequest();
      x.open("POST", url);
      for (const [k, v] of Object.entries(headers)) x.setRequestHeader(k, v);
      x.upload.onprogress = (e) => onProgress(e.loaded);
      x.onload = () => {
        if (x.status >= 200 && x.status < 300) {
          try {
            resolve(JSON.parse(x.responseText));
          } catch {
            reject(new ApiRequestError("internal", "The server's answer can't be read", x.status));
          }
        } else reject(xhrError(x));
      };
      x.onerror = () => reject(new ApiRequestError("network", "Could not reach the server", 0));
      x.onabort = () => reject(aborted());
      signal.addEventListener("abort", () => x.abort(), { once: true });
      x.send(body);
    });
  },
};

/** Where a send is. */
export type SendStage = "listing" | "asking" | "packaging" | "downloading" | "uploading" | "checking";

export interface SendProgress {
  stage: SendStage;
  /** Bytes moved (downloading, uploading). */
  done: number;
  /** Of these. */
  total: number;
}

/** What a stage says (`what`: "the playlist", "the items"). */
export function stageText(p: SendProgress, source: string, target: string, what = "the playlist"): string {
  switch (p.stage) {
    case "listing":
      return `Listing what ${what} ${what === "the playlist" ? "uses" : "use"}…`;
    case "asking":
      return `Asking ${target} which media it has…`;
    case "packaging":
      return `Packaging on ${source}…`;
    case "downloading":
      return `Fetching from ${source}…`;
    case "uploading":
      return `Sending to ${target}…`;
    case "checking":
      return `${target} is checking it…`;
  }
}

/** 0..1 over the two byte stages (download, then upload); the others count as nothing. */
export function progressFraction(p: SendProgress): number {
  const f = p.total > 0 ? Math.min(1, p.done / p.total) : 0;
  if (p.stage === "downloading") return f / 2;
  if (p.stage === "uploading") return 0.5 + f / 2;
  if (p.stage === "checking") return 1;
  return 0;
}

export interface SendOptions {
  /** The source's Codex (the box that holds the connected server's Codex). */
  source: PackagesClient;
  /** Its collection (the one the playlist or items are in; null: its active one). */
  sourceCollection: string | null;
  /** The playlist sent (Send to), or the items picked (Open from). */
  playlist?: string;
  items?: PackageItemRef[];
  /** The target's Codex, with Oriel's key for it. */
  target: PackagesClient;
  targetToken: string | null;
  /** The collection to compare with (null: a new collection). */
  collection: string | null;
  transport: Transport;
  onProgress: (p: SendProgress) => void;
  signal: AbortSignal;
}

export interface Sent {
  /** The target's preview of the uploaded package (against `collection`). */
  preview: PackagePreview;
  /** The package made on the source. */
  info: PackageInfo;
  /** Media files left out (the target has them). */
  omitted: number;
}

/**
 * Lists the playlist's media, asks the target which it has, makes the package without them,
 * moves it to the target and answers the target's preview (the apply comes after the
 * collision dialog). A cancel (`signal`) stops it; an upload that already reached the target is
 * dropped there.
 */
export async function sendPackage(o: SendOptions): Promise<Sent> {
  const check = () => {
    if (o.signal.aborted) throw aborted();
  };
  const step = (stage: SendStage, done = 0, total = 0) => o.onProgress({ stage, done, total });
  const base = { ...(o.sourceCollection ? { collection: o.sourceCollection } : {}), ...(o.playlist ? { playlist: o.playlist } : { items: o.items ?? [] }) };
  step("listing");
  const listed = await o.source.create({ ...base, listOnly: true });
  check();
  const shas = [...new Set(listed.manifest.media.map((m) => m.sha256))];
  step("asking");
  const have = shas.length ? (await o.target.have(shas)).have : [];
  check();
  step("packaging");
  const info = await o.source.create({ ...base, ...(have.length ? { omitMedia: have } : {}) });
  check();
  step("downloading", 0, info.size);
  const blob = await o.transport.download(o.source.fileUrl(info.id), (d) => step("downloading", d, info.size), o.signal);
  check();
  step("uploading", 0, blob.size);
  const headers: Record<string, string> = { "Content-Type": "application/octet-stream", Accept: "application/json" };
  if (o.targetToken) headers.Authorization = `Bearer ${o.targetToken}`;
  let preview = (await o.transport.upload(o.target.uploadUrl(), headers, blob, (d) => step("uploading", d, blob.size), o.signal)) as PackagePreview;
  if (o.signal.aborted) {
    void o.target.drop(preview.id).catch(() => {});
    throw aborted();
  }
  step("checking", blob.size, blob.size);
  if (o.collection && preview.comparedWith !== o.collection) {
    try {
      preview = await o.target.preview(preview.id, o.collection);
    } catch (e) {
      void o.target.drop(preview.id).catch(() => {});
      throw e;
    }
  }
  return { preview, info, omitted: have.length };
}

/** True for a cancel (not an error to show). */
export function isCancel(e: unknown): boolean {
  return e instanceof DOMException && e.name === "AbortError";
}
