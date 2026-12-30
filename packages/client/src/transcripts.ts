// Transcripts of recordings (`/api/v1/transcripts`, crates/protocol/README.md, "Transcripts of
// recordings"): the requests and what the transcript window decides (the model to use, the line
// being heard, the search). Plain TypeScript, unit tested.

import type {
  MakeTranscript,
  RecordingTranscript,
  TranscriptItem,
  TranscriptJob,
  TranscriptKept,
  TranscriptLine,
  TranscriptModel,
  TranscriptSound,
  TranscriptsStatus,
} from "$protocol";
import type { RestClient } from "./rest";

/** The server's capability. */
export const TRANSCRIPTS_CAPABILITY = "transcripts";
/** The language that means "whichever is spoken". */
export const AUTO_LANGUAGE = "auto";

/** Runs `fn` with the client of the server that keeps the recordings (a show box's: the Codex box's). */
export type TranscriptCall = <T>(fn: (rest: RestClient) => Promise<T>) => Promise<T>;

const itemPath = (item: string) => `/transcripts/items/${encodeURIComponent(item)}`;

function which(k: TranscriptKept): Record<string, string | number> {
  return { language: k.language, ...(k.track === null ? {} : { track: k.track }) };
}

export const readTranscripts = (rest: RestClient) => rest.get<TranscriptsStatus>("/transcripts");
export const readTranscriptItem = (rest: RestClient, item: string) => rest.get<TranscriptItem>(itemPath(item));
export const readTranscript = (rest: RestClient, item: string, k: TranscriptKept) => rest.get<RecordingTranscript>(`${itemPath(item)}/transcript`, which(k));
/** Asks for one: its job, or undefined when that one is kept already. */
export const makeTranscript = (rest: RestClient, item: string, ask: MakeTranscript) =>
  rest.request<TranscriptJob | undefined>("POST", `${itemPath(item)}/transcript`, ask);
export const deleteTranscript = (rest: RestClient, item: string, k: TranscriptKept) =>
  rest.request<TranscriptItem>("DELETE", `${itemPath(item)}/transcript`, undefined, which(k));
export const cancelTranscript = (rest: RestClient, job: number) => rest.request<void>("DELETE", `/transcripts/jobs/${job}`);
export const downloadModel = (rest: RestClient, name: string) => rest.request<void>("POST", `/transcripts/models/${encodeURIComponent(name)}`);
export const stopModelDownload = (rest: RestClient, name: string) => rest.request<void>("DELETE", `/transcripts/models/${encodeURIComponent(name)}`);
export const readSound = (rest: RestClient, item: string) => rest.get<TranscriptSound>(`${itemPath(item)}/sound`);

async function file(rest: RestClient, path: string, params: Record<string, string | number>): Promise<Response> {
  const r = await fetch(rest.url(path, params, true), { headers: rest.sessionHeader() });
  if (!r.ok) {
    const j = (await r.json().catch(() => null)) as { error?: { message?: string } } | null;
    throw new Error(j?.error?.message ?? `HTTP ${r.status}`);
  }
  return r;
}

/** A transcript as a file: plain text, or subtitles (SRT). */
export const transcriptFile = (rest: RestClient, item: string, k: TranscriptKept, format: "txt" | "srt"): Promise<Blob> =>
  file(rest, `${itemPath(item)}/transcript`, { ...which(k), format }).then((r) => r.blob());

/** A piece of an item's sound (Ogg Opus or WAV). */
export const soundPiece = (rest: RestClient, item: string, index: number, track: number | null): Promise<ArrayBuffer> =>
  file(rest, `${itemPath(item)}/sound/${index}`, track === null ? {} : { track }).then((r) => r.arrayBuffer());

// ---- What the window decides ----

/** A job that hasn't ended. */
export const jobActive = (j: TranscriptJob) => j.state === "queued" || j.state === "running";

/** `item`'s job under way (or waiting), if any. */
export const jobFor = (st: TranscriptsStatus | null, item: string | null): TranscriptJob | null =>
  (item && st?.jobs.find((j) => j.item === item && jobActive(j))) || null;

/** The models that understand `language`. */
export function modelsFor(models: TranscriptModel[], language: string): TranscriptModel[] {
  return models.filter((m) => language === "en" || !m.englishOnly);
}

/** Good first: accurate, and still done in reasonable time without a graphics card. */
const PREFERRED = ["small.en", "small", "base.en", "base", "medium.en", "medium", "tiny.en", "tiny"];

/** The model to start with: the best one on the server for `language`, else the one to download. */
export function pickModel(models: TranscriptModel[], language: string): string {
  const fit = modelsFor(models, language);
  const rank = (m: TranscriptModel) => {
    const i = PREFERRED.indexOf(m.name);
    return i < 0 ? PREFERRED.length : i;
  };
  const best = (l: TranscriptModel[]) => [...l].sort((a, b) => rank(a) - rank(b))[0]?.name;
  return best(fit.filter((m) => m.installed)) ?? best(fit) ?? "";
}

/** "466 MB", "1.5 GB". */
export const modelSize = (mb: number) => (mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb} MB`);

/** A model as a choice. */
export const modelLabel = (m: TranscriptModel) => `${m.name} · ${m.note}${m.installed ? "" : ` · ${modelSize(m.sizeMb)} download`}`;

/** "4:05", "1:02:09". */
export function transcriptClock(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
}

/** The line being heard at `ms`: the last that has started (−1: before the first). */
export function lineAt(lines: TranscriptLine[], ms: number): number {
  let lo = 0;
  let hi = lines.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid]!.startMs <= ms) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

/** The places of the lines with `query` in them, small and capital letters alike (all without one). */
export function searchLines(lines: TranscriptLine[], query: string): number[] {
  const q = query.trim().toLowerCase();
  const all = lines.map((_, i) => i);
  return q ? all.filter((i) => lines[i]!.text.toLowerCase().includes(q)) : all;
}

/** `text` cut at each `query`: the odd pieces are the matches. */
export function markText(text: string, query: string): string[] {
  const q = query.trim().toLowerCase();
  const low = text.toLowerCase();
  // (A letter whose small form is longer would shift the places.)
  if (!q || low.length !== text.length) return [text];
  const out: string[] = [];
  let from = 0;
  for (let at = low.indexOf(q); at >= 0; at = low.indexOf(q, from)) {
    out.push(text.slice(from, at), text.slice(at, at + q.length));
    from = at + q.length;
  }
  out.push(text.slice(from));
  return out;
}

/** What to listen to: a recording's whole or a track, a file's sound tracks (its first is `""`, as it is kept). */
export function trackChoices(item: TranscriptItem | null): { value: string; label: string }[] {
  if (!item) return [];
  const all = item.tracks.map((t) => ({ value: !item.recording && t.track === 0 ? "" : String(t.track), label: t.name }));
  return item.recording ? [{ value: "", label: "Everything" }, ...all] : all;
}

/** A kept transcript's name: what it is of, and its language. */
export function keptLabel(k: TranscriptKept, item: TranscriptItem | null, st: TranscriptsStatus | null): string {
  const language = st?.languages.find((l) => l.code === k.language)?.name ?? k.language;
  if (!item || (!item.recording && item.tracks.length < 2 && k.track === null)) return language;
  // (A file's first sound track is kept as the file's own.)
  const track = k.track ?? (item.recording ? null : 0);
  const of = track === null ? "Everything" : (item.tracks.find((t) => t.track === track)?.name ?? `Track ${track + 1}`);
  return `${of} · ${language}`;
}

/** Whether `a` and `b` are the same transcript. */
export const sameKept = (a: TranscriptKept | null, b: TranscriptKept | null) => !!a && !!b && a.track === b.track && a.language === b.language;

/** A file name for `title` (what no system takes in one left out). */
export const transcriptFileName = (title: string, format: "txt" | "srt") =>
  `${title.replace(/[\\/:*?"<>|\u0000-\u001f]+/g, " ").replace(/\s+/g, " ").trim() || "Transcript"}.${format}`;
