// The app's toasts: an action's failure (a refused change, an unreachable server), shown for a
// few seconds at the bottom of the window. The same message again counts up instead of stacking.

import { errorText } from "@vesper/client";

export interface ToastItem {
  id: number;
  level: "info" | "warning" | "error";
  message: string;
  count: number;
}

const SHOW_MS = 6000;

class Toasts {
  items = $state<ToastItem[]>([]);
  private next = 1;
  private timers = new Map<number, ReturnType<typeof setTimeout>>();

  push(level: ToastItem["level"], message: string) {
    const same = this.items.find((t) => t.message === message && t.level === level);
    if (same) {
      same.count++;
      this.arm(same.id);
      return;
    }
    const id = this.next++;
    this.items = [...this.items.slice(-3), { id, level, message, count: 1 }];
    this.arm(id);
  }

  /** An action's failure, in the server's words. */
  error(what: string, e: unknown) {
    this.push("error", `${what}: ${errorText(e)}`);
  }

  dismiss(id: number) {
    clearTimeout(this.timers.get(id));
    this.timers.delete(id);
    this.items = this.items.filter((t) => t.id !== id);
  }

  private arm(id: number) {
    clearTimeout(this.timers.get(id));
    this.timers.set(
      id,
      setTimeout(() => this.dismiss(id), SHOW_MS),
    );
  }
}

export const toasts = new Toasts();
