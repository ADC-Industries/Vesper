// The site's state (Svelte 5 runes): what this box can do (its capabilities) and its part in
// the site's Codex (`GET /codex`: role, active collection, sync), refetched on `codexChanged`.
// The connection pill shows it.
//
// `sitePage` is the Site page's state (site/sitePage.svelte.ts, shared with the web admin
// panel) over Oriel's main connection (`orielSiteHost`).

import { changes } from "./events";
import { session } from "./session.svelte";
import { shell } from "./shell.svelte";
import { creds } from "./prefs";
import { errorText } from "@vesper/client";
import { boxName } from "../server/codexBox";
import { SitePageState } from "../site/sitePage.svelte";
import type { SiteHost } from "../site/host";
import { setupView } from "../site/setup.svelte";
import { PREFS_SCHEMA, PrefsWatcher, collectPrefs, mergePrefs, prefsFromBackup, type Prefs } from "../pages/settings/prefsBackup";
import type { CodexStatus, OrielPreferencesBackup } from "$protocol";

class SiteState {
  codex = $state.raw<CodexStatus | null>(null);
  /** The setup wizard was left for later ("Finish later") on this connection. */
  setupLater = $state(false);

  /** The setup wizard shows: the site isn't set up and this window holds its setup. */
  get wizardOpen(): boolean {
    return !this.setupLater && setupView(sitePage.status?.setup) === "wizard";
  }

  /** True when the server announces `cap` in `GET /server`'s capabilities. */
  has(cap: string): boolean {
    return !!session.server?.capabilities.includes(cap);
  }

  /** Refetches the Codex status (quietly: an older server without `/codex` leaves it null). */
  async loadCodex(): Promise<void> {
    const conn = session.conn;
    if (!conn || !this.has("codex")) {
      this.codex = null;
      return;
    }
    try {
      const c = await conn.rest.codex();
      if (session.conn === conn) this.codex = c;
    } catch {
      /* shown as unknown */
    }
  }

  /** Called once per connection (session.begin): loads, and follows `codexChanged` / `siteChanged`. */
  attach(): () => void {
    this.codex = null;
    void this.loadCodex();
    sitePage.reset();
    this.setupLater = false;
    // The site's status, for the setup wizard (shown while this PC holds a new site's setup).
    if (this.has("site")) void sitePage.loadStatus();
    const offCodex = changes.on("codexChanged", (e) => {
      if (e.parts.includes("status") || e.parts.includes("collections")) void this.loadCodex();
      sitePage.codexChanged(e.parts);
    });
    const offSite = changes.on("siteChanged", (e) => sitePage.siteChanged(e.parts));
    const offEvent = changes.on("siteEvent", (e) => sitePage.siteEvent(e.event));
    // Events sent while the socket was down are missed: read "Recently" again after a reconnect.
    const offSynced = session.conn?.onSynced((reconnect) => {
      if (!reconnect) return;
      sitePage.reconnected();
      // (The setup may have changed meanwhile: the wizard.)
      if (this.has("site")) void sitePage.loadStatus();
    });
    const offPrefs = orielPrefs.start();
    return () => {
      offCodex();
      offSite();
      offEvent();
      offSynced?.();
      offPrefs();
    };
  }
}

export const siteState = new SiteState();

export type { SiteAnswer, SiteAsk } from "../site/sitePage.svelte";

/** The Site pages' host in Oriel: the main connection, its notices and the shell's dialogs.
 *  On a show box the Codex box's questions offer to pair with it or connect Oriel to it. */
export const orielSiteHost: SiteHost = {
  rest: () => session.conn?.rest ?? null,
  serverId: () => session.server?.id ?? null,
  serverName: () => session.server?.name ?? null,
  has: (cap) => siteState.has(cap),
  codex: () => siteState.codex,
  siteKey: (serverId) => session.siteKey(serverId),
  clientId: () => session.editor?.clientId ?? null,
  notice: (level, text, key) => session.conn?.pushNotice(level, text, key ?? null),
  confirm: (title, message, confirm, danger) => shell.confirm(title, message, confirm, danger),
  askText: (title, value, confirm, label) => shell.askText(title, value, confirm, label),
  codexBoxPrompts: () => ({
    ask: (box) => shell.confirm("Codex box", `Backups and exports are kept on ${boxName(box, siteState.codex?.sync?.name)}. Use it for this?`, `Use ${boxName(box, siteState.codex?.sync?.name)}`, false),
    unpaired: async (box) => {
      const name = boxName(box, siteState.codex?.sync?.name);
      const go = await shell.confirm(
        "Codex box",
        `Backups and exports are kept on ${name}, and this computer isn't paired with it (Oriel reaches this box as the box itself). Pair it with ${name} now? Oriel comes back to this box afterwards.`,
        `Pair with ${name}`,
        false,
      );
      if (go) await session.pairWithCodexBox(box);
    },
    unreachable: async (box) => {
      const where = box.addresses.length ? box.addresses.map((a) => a.replace(/^https?:\/\//, "")).join(", ") : "no address known yet";
      const go = await shell.confirm("Codex box unreachable", `${boxName(box, siteState.codex?.sync?.name)} didn't answer (${where}). Connect Oriel to it instead? The show on this box keeps playing.`, "Connect to it", false);
      if (!go) return;
      const address = await shell.askText(`Connect to ${boxName(box, siteState.codex?.sync?.name)}`, box.addresses[0] ?? "", "Connect", "Address");
      if (address) await session.connectFromMain(address, { codexBox: box.serverId });
    },
  }),
};

export const sitePage = new SitePageState(orielSiteHost);

/**
 * Oriel's preferences backup (plan 4.10): saved to the Codex (`PUT /codex/backups/oriel`) a
 * few seconds after they change, and "Restore my Oriel settings" (this computer's own backup,
 * or another Oriel computer's set). On a show box they go to the Codex box once the operator
 * agreed to use it (never asked from the background).
 */
class OrielPrefsState {
  /** This computer's newest backup, once read (null: none, or not read). */
  backup = $state.raw<OrielPreferencesBackup | null>(null);
  /** Why the last save failed, or null. */
  problem = $state<string | null>(null);
  lastSaved = $state<string | null>(null);
  /** A show box: the backup is kept on the Codex box and the operator hasn't agreed to use it
   *  yet. Saving waits (no retries in the background) until they do (`useCodexBox`). */
  elsewhere = $state(false);
  private watcher: PrefsWatcher | null = null;

  /** Starts watching for this connection (from siteState.attach). */
  start(): () => void {
    this.backup = null;
    this.problem = null;
    this.elsewhere = false;
    if (!siteState.has("codex")) return () => {};
    const w = new PrefsWatcher({
      read: () => collectPrefs((k) => creds.pref(k)),
      save: (p) => this.save(p),
    });
    this.watcher = w;
    const t = setInterval(() => w.check(), 2000);
    w.check();
    void this.load();
    return () => {
      clearInterval(t);
      w.stop();
      if (this.watcher === w) this.watcher = null;
    };
  }

  private async save(p: Prefs): Promise<boolean> {
    const run = sitePage.codexBoxQuiet((c) => c.saveOrielPreferences({ schemaVersion: PREFS_SCHEMA, preferences: p }));
    if (!run) return false;
    try {
      const r = await run;
      this.lastSaved = r.snapshot.takenAt;
      this.problem = null;
      this.elsewhere = false;
      return true;
    } catch (e) {
      this.problem = errorText(e);
      // Kept on the Codex box: retrying here would only be refused again every few seconds.
      this.elsewhere = this.problem.startsWith("Kept on ");
      return this.elsewhere;
    }
  }

  /** The operator agreed to use the Codex box (a show box): save now and read the backup there. */
  async useCodexBox() {
    await sitePage.useCodexBox();
    if (!sitePage.managedOn) return;
    await this.save(collectPrefs((k) => creds.pref(k)));
    await this.load();
  }

  async load() {
    const run = sitePage.codexBoxQuiet((c) => c.orielPreferences());
    if (!run) return;
    try {
      this.backup = await run;
    } catch {
      this.backup = null;
    }
  }

  /** Writes restored preferences and reloads Oriel so every page picks them up. */
  apply(backup: Prefs) {
    const merged = mergePrefs(collectPrefs((k) => creds.pref(k)), backup);
    for (const [k, v] of Object.entries(merged)) creds.setPref(k, v);
    this.watcher?.markSaved(merged);
    location.reload();
  }

  /** "Restore my Oriel settings" from this computer's own backup. */
  async restoreOwn() {
    const b = await sitePage.admin("Restoring Oriel's settings", () => sitePage.codexBox((c) => c.orielPreferences()));
    const p = b ? prefsFromBackup(b) : null;
    if (p) this.apply(p);
    else if (b) sitePage.fail(new Error("the backup was made by a newer Oriel"), "Restoring Oriel's settings");
  }

  /** Takes over another Oriel computer's backup (its newest, or `snapshot`): any paired
   * client may, no admin needed. */
  async restoreFrom(setId: string, snapshot?: string) {
    let b: OrielPreferencesBackup;
    try {
      b = await sitePage.codexBox((c) => c.orielPreferences(snapshot, setId));
    } catch (e) {
      sitePage.fail(e, "Taking over Oriel's settings");
      return;
    }
    const p = prefsFromBackup(b);
    if (p) this.apply(p);
    else sitePage.fail(new Error("that backup was made by a newer Oriel"), "Taking over Oriel's settings");
  }
}

export const orielPrefs = new OrielPrefsState();
