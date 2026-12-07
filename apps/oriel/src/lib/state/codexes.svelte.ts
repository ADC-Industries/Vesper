// The Library's Codex switcher (several Codexes in one site): which Codex the library is on
// (the one the connected server shows), the site's others, and switching: Oriel connects to
// the server holding the chosen Codex (its library, edits and show), remembering the choice on
// this computer (server/siteCodexes).

import type { SiteCodex, SiteCodexes } from "$protocol";
import { CodexClient } from "../server/codex";
import { CODEX_PREF, answeringAddress, currentCodex, orderCodexes, rememberedElsewhere } from "../server/siteCodexes";
import { errorText } from "@vesper/client";
import { creds } from "./prefs";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";

class CodexesState {
  site = $state.raw<SiteCodexes | null>(null);
  loading = $state(false);
  busy = $state(false);
  problem = $state<string | null>(null);
  private seq = 0;

  /** The Codexes, the site server's first. */
  get list(): SiteCodex[] {
    return orderCodexes(this.site?.codexes ?? []);
  }
  /** The one the library is on. */
  get current(): SiteCodex | null {
    return currentCodex(this.site);
  }
  /** This computer's choice, when the library is on another one and it answers. */
  get remembered(): SiteCodex | null {
    return rememberedElsewhere(this.site, creds.pref(CODEX_PREF));
  }

  async load() {
    const rest = session.conn?.rest;
    const seq = ++this.seq;
    if (!rest) {
      this.site = null;
      return;
    }
    this.loading = true;
    try {
      const s = await new CodexClient(rest).siteCodexes();
      if (seq !== this.seq) return;
      this.site = s;
      this.problem = s.problem ?? null;
    } catch (e) {
      if (seq === this.seq) this.problem = errorText(e);
    } finally {
      if (seq === this.seq) this.loading = false;
    }
  }

  /** Works in `c`'s Codex: Oriel connects to its server (asked first); remembered here. */
  async switchTo(c: SiteCodex) {
    if (this.busy) return;
    const cur = this.current;
    if (cur?.serverId === c.serverId) {
      creds.setPref(CODEX_PREF, c.serverId);
      return;
    }
    const ok = await shell.confirm(
      `Work in ${c.name}'s Codex`,
      `Oriel connects to ${c.name} to work in its Codex: its library, its edits and its show. This computer remembers the choice. The show on ${session.server?.name ?? "this server"} keeps playing.`,
      `Connect to ${c.name}`,
      false,
    );
    if (!ok) return;
    this.busy = true;
    this.problem = null;
    try {
      const address = await answeringAddress(c);
      if (!address) {
        this.problem = `${c.name} didn't answer${c.addresses.length ? ` (${c.addresses.map((a) => a.replace(/^https?:\/\//, "")).join(", ")})` : ""}.`;
        return;
      }
      creds.setPref(CODEX_PREF, c.serverId);
      await session.connectFromMain(address, { codexBox: c.serverId });
    } catch (e) {
      this.problem = errorText(e);
    } finally {
      this.busy = false;
    }
  }
}

export const codexes = new CodexesState();
