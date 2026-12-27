// Transcripts of recordings in the apps: the server's status followed while a window looks
// (every second while something is being made or downloaded, else every ten), and the sound
// beside the text, played on this computer only: a sound file through the browser's player, a
// desk recording from its pieces through WebAudio.

import type { MakeTranscript, TranscriptJob, TranscriptSound, TranscriptsStatus } from "$protocol";
import { errorText } from "./errors";
import {
  cancelTranscript,
  downloadModel,
  jobActive,
  jobFor,
  makeTranscript,
  readTranscripts,
  soundPiece,
  stopModelDownload,
  type TranscriptCall,
} from "./transcripts";

export class TranscriptsWatch {
  /** Null until read. */
  status = $state.raw<TranscriptsStatus | null>(null);
  /** Why it couldn't be read. */
  problem = $state<string | null>(null);
  private timer: ReturnType<typeof setTimeout> | null = null;
  private lookers = 0;

  constructor(readonly call: TranscriptCall) {}

  /** Reads it now and again until the function returned is called (`$effect`). */
  follow(): () => void {
    if (++this.lookers === 1) void this.tick();
    return () => {
      if (--this.lookers === 0 && this.timer) {
        clearTimeout(this.timer);
        this.timer = null;
      }
    };
  }

  private async tick() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    await this.refresh();
    if (!this.lookers || this.timer) return;
    const soon = !!this.status && (!!this.status.download || this.status.jobs.some(jobActive));
    this.timer = setTimeout(() => void this.tick(), soon ? 1000 : 10_000);
  }

  async refresh(): Promise<void> {
    try {
      this.status = await this.call(readTranscripts);
      this.problem = null;
    } catch (e) {
      this.problem = errorText(e);
    }
  }

  jobFor(item: string | null): TranscriptJob | null {
    return jobFor(this.status, item);
  }

  /** A job's end, once it has one. */
  ended(job: number): TranscriptJob | null {
    return this.status?.jobs.find((j) => j.job === job && !jobActive(j)) ?? null;
  }

  async make(item: string, ask: MakeTranscript): Promise<TranscriptJob | null> {
    const j = await this.call((rest) => makeTranscript(rest, item, ask));
    await this.tick();
    return j ?? null;
  }

  async cancel(job: number): Promise<void> {
    await this.call((rest) => cancelTranscript(rest, job));
    await this.tick();
  }

  async download(model: string): Promise<void> {
    await this.call((rest) => downloadModel(rest, model));
    await this.tick();
  }

  async stopDownload(model: string): Promise<void> {
    await this.call((rest) => stopModelDownload(rest, model));
    await this.tick();
  }
}

/** The sound beside a transcript. */
export interface TranscriptPlayer {
  readonly playing: boolean;
  /** Where it is, seconds. */
  readonly at: number;
  /** Its length, seconds (0: not known yet). */
  readonly seconds: number;
  /** Why it doesn't play. */
  readonly problem: string | null;
  play(): void;
  pause(): void;
  seek(seconds: number): void;
  close(): void;
}

/** A sound file at `src`. */
export class FilePlayer implements TranscriptPlayer {
  playing = $state(false);
  at = $state(0);
  seconds = $state(0);
  problem = $state<string | null>(null);
  private el: HTMLAudioElement;

  constructor(src: string, seconds: number | null) {
    this.seconds = seconds ?? 0;
    const el = new Audio();
    el.preload = "metadata";
    el.ontimeupdate = () => (this.at = el.currentTime);
    el.onplay = () => (this.playing = true);
    el.onpause = () => (this.playing = false);
    el.onended = () => (this.playing = false);
    el.onloadedmetadata = () => {
      if (Number.isFinite(el.duration)) this.seconds = el.duration;
    };
    el.onerror = () => {
      this.playing = false;
      this.problem = "This computer can't play this sound.";
    };
    el.src = src;
    this.el = el;
  }

  play() {
    this.el.play().catch(() => {
      if (!this.problem) this.problem = "This computer can't play this sound.";
    });
  }

  pause() {
    this.el.pause();
  }

  seek(seconds: number) {
    this.at = Math.max(0, seconds);
    this.el.currentTime = this.at;
  }

  close() {
    this.el.onerror = null;
    this.el.pause();
    this.el.removeAttribute("src");
    this.el.load();
  }
}

/** A desk recording from its pieces, put end to end. */
export class PiecePlayer implements TranscriptPlayer {
  playing = $state(false);
  at = $state(0);
  problem = $state<string | null>(null);
  readonly seconds: number;
  private ctx: AudioContext | null = null;
  private nodes = new Set<AudioBufferSourceNode>();
  private kept = new Map<number, Promise<AudioBuffer>>();
  /** Each start, pause and jump: what an older one still loads is dropped. */
  private turn = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  /** The recording's second at the audio clock's zero, and up to where it is lined up. */
  private zero = 0;
  private lined = 0;

  constructor(
    private sound: TranscriptSound,
    private load: (index: number) => Promise<ArrayBuffer>,
  ) {
    this.seconds = sound.seconds;
  }

  static of(call: TranscriptCall, item: string, track: number | null, sound: TranscriptSound) {
    return new PiecePlayer(sound, (i) => call((rest) => soundPiece(rest, item, i, track)));
  }

  play() {
    if (this.playing) return;
    if (this.at >= this.seconds - 0.05) this.at = 0;
    this.problem = null;
    this.playing = true;
    void this.run(this.at);
  }

  pause() {
    this.look();
    this.halt();
  }

  seek(seconds: number) {
    const on = this.playing;
    this.halt();
    this.at = Math.min(Math.max(0, seconds), this.seconds);
    if (on) this.play();
  }

  close() {
    this.halt();
    this.kept.clear();
    void this.ctx?.close().catch(() => {});
    this.ctx = null;
  }

  private halt() {
    this.turn++;
    this.playing = false;
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    for (const n of this.nodes) n.stop();
    this.nodes.clear();
  }

  /** Reads the clock into `at`. */
  private look() {
    if (this.playing && this.ctx && this.nodes.size) this.at = Math.max(this.at, Math.min(this.ctx.currentTime + this.zero, this.lined));
  }

  private piece(ctx: AudioContext, i: number): Promise<AudioBuffer> {
    let p = this.kept.get(i);
    if (!p) {
      p = this.load(i).then((b) => ctx.decodeAudioData(b));
      this.kept.set(i, p);
      p.catch(() => this.kept.delete(i));
      // The latest few are enough.
      for (const k of [...this.kept.keys()].slice(0, -6)) this.kept.delete(k);
    }
    return p;
  }

  private async run(from: number) {
    const turn = this.turn;
    const mine = () => this.turn === turn;
    try {
      const ctx = (this.ctx ??= new AudioContext());
      if (ctx.state === "suspended") await ctx.resume();
      if (!mine()) return;
      this.timer = setInterval(() => this.look(), 100);
      const len = this.sound.pieceSeconds;
      const first = Math.min(Math.floor(from / len), this.sound.pieces - 1);
      for (let i = first; i < this.sound.pieces; i++) {
        const start = i * len;
        const end = Math.min(start + len, this.seconds);
        const skip = i === first ? from - start : 0;
        const buf = await this.piece(ctx, i);
        if (!mine()) return;
        // The next one fetched meanwhile.
        if (i + 1 < this.sound.pieces) this.piece(ctx, i + 1).catch(() => {});
        // Straight after the one before; one that came late starts now.
        const due = start + skip - this.zero;
        const soon = ctx.currentTime + 0.03;
        const when = i === first || due < soon ? soon : due;
        this.zero = start + skip - when;
        this.lined = end;
        const node = ctx.createBufferSource();
        node.buffer = buf;
        node.connect(ctx.destination);
        node.onended = () => this.nodes.delete(node);
        node.start(when, skip, Math.max(0, end - start - skip));
        this.nodes.add(node);
        // Two pieces ahead at most.
        while (mine() && this.lined - (ctx.currentTime + this.zero) > len) await new Promise((r) => setTimeout(r, 200));
        if (!mine()) return;
      }
      while (mine() && ctx.currentTime + this.zero < this.seconds) await new Promise((r) => setTimeout(r, 100));
      if (!mine()) return;
      this.at = this.seconds;
      this.halt();
    } catch (e) {
      if (!mine()) return;
      this.problem = `The sound didn't come: ${errorText(e)}`;
      this.halt();
    }
  }
}
