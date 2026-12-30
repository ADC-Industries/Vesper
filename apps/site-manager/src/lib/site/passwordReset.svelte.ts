// A forgotten admin password, reset without the old one: only on the PC whose own Vesper server
// this window shows. The browser on that PC is the server machine itself (trusted local: the
// server takes the new password without the current one). The desktop app reaches the server
// through its Launcher's link, as every PC does, so there it asks this PC's Launcher, which sets
// it over loopback (the shell's `password_reset_server` and `password_reset`).

import { shellInvoke, type Invoke } from "@vesper/client";

/** What the reset needs of the app. */
export interface ResetHost {
  /** This window is the server machine's own (no pairing). */
  readonly local: boolean;
  serverId(): string | null;
  notice(level: "info", text: string, key?: string): void;
}

export class PasswordReset {
  /** The server on this PC, as its Launcher says (null: none, or a browser). */
  private launchers = $state<string | null>(null);
  /** The form is open. */
  open = $state(false);

  constructor(
    private readonly host: ResetHost,
    /** Sets it as the server machine: true, or what went wrong. */
    private readonly direct: (password: string) => Promise<true | string>,
    private readonly invoke: () => Promise<Invoke | null> = shellInvoke,
  ) {}

  /** The reset can be done from this window. */
  get here(): boolean {
    return this.host.local || (this.launchers !== null && this.launchers === this.host.serverId());
  }

  /** Asks this PC's Launcher which server runs here (when Security or the unlock question opens). */
  async look(): Promise<void> {
    if (this.host.local) return;
    const invoke = await this.invoke().catch(() => null);
    this.launchers = invoke ? await invoke<string | null>("password_reset_server").catch(() => null) : null;
  }

  /** Sets the new password: true, or what went wrong. */
  async reset(password: string): Promise<true | string> {
    if (!this.here) return "The admin password is reset on the server's own PC only.";
    if (this.host.local) {
      const r = await this.direct(password);
      if (r !== true) return r;
    } else {
      try {
        const invoke = await this.invoke();
        if (!invoke) return "The Vesper Launcher on this PC doesn't answer.";
        await invoke<null>("password_reset", { password });
      } catch (e) {
        return e instanceof Error ? e.message : String(e);
      }
    }
    this.open = false;
    this.host.notice("info", "The admin password was reset. Unlock admin with the new one.", "site:passwordReset");
    return true;
  }
}
