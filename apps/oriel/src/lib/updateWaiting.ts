// Oriel's update waiting until Oriel is closed (Windows: the Launcher can't replace the program
// of an open app). The Launcher on this PC holds it (`GET/POST
// /launcher/v1/products/vesper-oriel/waiting`, through the desktop shell's `launcher_waiting`
// and `launcher_waiting_answer`); Oriel asks the question itself, "Vesper Oriel is open. Close it
// and update now?", and says so every few seconds (`asking`) so the Launcher's tray doesn't ask
// too. "Close and update": the shell closes Oriel, the Launcher updates it and the tray opens it
// again. "Later" (or Esc): not asked again until the update is started again.

import type { WaitingAnswer, WaitingUpdate } from "$protocol";
import type { SaveStatus } from "./edit/queue";

export const ORIEL = "Vesper Oriel";

/** Whether Oriel asks about `w` (waiting, not put off, not closing already). */
export const asks = (w: WaitingUpdate | null | undefined): w is WaitingUpdate => !!w && !w.later && !w.closing;

/** The question's title. */
export const title = (name = ORIEL): string => `${name} is open. Close it and update now?`;

/** The question's words for the version waiting. */
export const text = (to: string, name = ORIEL): string => `Version ${to} is ready. ${name} closes, updates and opens again by itself.`;

/** Why Oriel stays open after "Close and update": Reflow typing that isn't saved (null: saved). */
export function unsavedText(s: SaveStatus): string | null {
  switch (s) {
    case "saved":
      return null;
    case "offline":
      return "Your typing in Reflow isn't saved yet: the server can't be reached. Oriel stays open until it is saved.";
    case "locked":
      return "Your typing in Reflow isn't saved: someone else is editing this presentation. Use “Copy my typing” in Reflow first.";
    case "conflict":
      return "Your typing in Reflow isn't saved: someone else changed the same slide. Answer that in Reflow first.";
    case "saving":
      return "Your typing in Reflow is still being saved. Try Close and update again in a moment.";
  }
}

/** The desktop shell's commands (`invoke`). */
export type Shell = <T>(cmd: string, args?: Record<string, unknown>) => Promise<T>;

/** How often the Launcher is asked: while the question shows, otherwise, and after it didn't answer. */
export const POLL_ASKING_MS = 3_000;
export const POLL_MS = 5_000;
export const POLL_NO_LAUNCHER_MS = 30_000;

/** Oriel's waiting update, read from the Launcher (`tick`) and answered (`answer`). */
export class UpdateWaiting {
  current: WaitingUpdate | null = null;

  constructor(
    private readonly shell: Shell,
    private readonly changed: (w: WaitingUpdate | null) => void = () => {},
  ) {}

  /** Reads the waiting update (saying "asking" while the question shows): the next read's delay. */
  async tick(): Promise<number> {
    try {
      let w = asks(this.current) ? await this.send("asking") : await this.shell<WaitingUpdate | null>("launcher_waiting");
      if (asks(w) && !asks(this.current)) w = await this.send("asking");
      this.set(w);
      return asks(w) ? POLL_ASKING_MS : POLL_MS;
    } catch {
      // No Launcher on this PC (or it is restarting): nothing waits that Oriel knows of.
      this.set(null);
      return POLL_NO_LAUNCHER_MS;
    }
  }

  /** "Close and update" (the shell then closes Oriel) or "Later". Close and update first saves
   * the Reflow typing (`save`); when it can't be saved Oriel stays open, nothing is answered and
   * the reason is returned (null: answered). */
  async answer(a: "closeAndUpdate" | "later", save: () => Promise<SaveStatus> = async () => "saved"): Promise<string | null> {
    if (a === "closeAndUpdate") {
      const why = unsavedText(await save());
      if (why) return why;
    }
    this.set(await this.send(a));
    return null;
  }

  private send(answer: WaitingAnswer): Promise<WaitingUpdate | null> {
    return this.shell<WaitingUpdate | null>("launcher_waiting_answer", { answer });
  }

  private set(w: WaitingUpdate | null): void {
    this.current = w;
    this.changed(w);
  }
}
