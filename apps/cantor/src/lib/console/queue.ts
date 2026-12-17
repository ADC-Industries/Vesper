// The Console's command queue: a fader being dragged makes many changes a second; each control
// (its key: `ch:3:level`, `bus:aux:2:fader`, …) keeps only its latest, and the queue sends what
// it holds as one `PATCH` at a time, at most every `gapMs`. While a control's change is on its
// way, the value it was moved to is shown (`shown`), so the fader doesn't jump back to the
// desk's older state. Pure of Svelte (unit tested); the page makes it reactive through
// `onChange`.

import type { CantorCommand } from "$protocol";

/** At most this many commands in one `PATCH` (the server's limit is 64). */
export const MAX_BATCH = 64;

export class CommandQueue {
  private pending = new Map<string, { cmd: CantorCommand; value?: number }>();
  private overrides = new Map<string, number>();
  private busy = false;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private lastSent = -Infinity;

  constructor(
    private send: (cmds: CantorCommand[]) => Promise<void>,
    private o: { gapMs?: number; onError?: (e: unknown) => void; onChange?: () => void; now?: () => number } = {},
  ) {}

  /** Queues `cmd` for control `key` (replacing what it held), showing `value` until it lands. */
  push(key: string, cmd: CantorCommand, value?: number) {
    this.pending.delete(key);
    this.pending.set(key, value === undefined ? { cmd } : { cmd, value });
    if (value !== undefined) this.overrides.set(key, value);
    this.o.onChange?.();
    this.pump();
  }

  /** The value shown for `key` while its change is on its way. */
  shown(key: string): number | undefined {
    return this.overrides.get(key);
  }

  /** Commands still to send (tests). */
  get size(): number {
    return this.pending.size;
  }

  /** Sends now what is held (the gap is kept between sends). */
  private pump() {
    if (this.busy || this.timer || !this.pending.size) return;
    const now = this.o.now?.() ?? Date.now();
    const wait = this.lastSent + (this.o.gapMs ?? 40) - now;
    if (wait > 0) {
      this.timer = setTimeout(() => {
        this.timer = null;
        this.pump();
      }, wait);
      return;
    }
    void this.flush();
  }

  /** Sends one batch and waits for it (tests call it directly). */
  async flush(): Promise<void> {
    if (this.busy || !this.pending.size) return;
    const batch = [...this.pending.entries()].slice(0, MAX_BATCH);
    for (const [k] of batch) this.pending.delete(k);
    this.busy = true;
    this.lastSent = this.o.now?.() ?? Date.now();
    try {
      await this.send(batch.map(([, p]) => p.cmd));
    } catch (e) {
      this.o.onError?.(e);
    } finally {
      this.busy = false;
      // A control moved again meanwhile keeps showing its newer value.
      for (const [k] of batch) if (!this.pending.has(k)) this.overrides.delete(k);
      this.o.onChange?.();
      this.pump();
    }
  }

  /** Drops everything held (the connection went). */
  clear() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.pending.clear();
    this.overrides.clear();
    this.o.onChange?.();
  }
}
