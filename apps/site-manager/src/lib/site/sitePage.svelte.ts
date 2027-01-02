// The site's state (Svelte 5 runes), on what both apps share (`SiteAdmin`, `@vesper/client/site`):
// the site's status and settings, its PCs and the PCs waiting for approval, pairing codes,
// devices, join requests, the site code, events, keys, users, audit and membership (refetched
// on `siteChanged`, or as the owner polls), and the Codex's protection: settings backups and
// restores, nightly exports and imports (refetched on `codexChanged`). On a show box the
// Codex's routes answer `409 codexElsewhere`: they go through a side connection to the Codex
// box (plan 2.5). Admin actions refused with 403 ask to unlock admin with the site's admin
// password (or to sign in) in this window, and run again. The setup (`POST /site/setup`, take
// over) is here too, for the setup wizard.
//
// It reaches its connection only through a `SiteHost` (`@vesper/client/site`): the app's
// (shell/app.svelte.ts), or a test's.

import type {
  AcknowledgedAlert,
  BackupSetSummary,
  CloudBackup,
  CloudBackupPut,
  CodexBox,
  CodexExportStatus,
  CodexStatus,
  CodexStorage,
  FinishSetup,
  JoinCodeInfo,
  JoinRequestInfo,
  PairingRequest,
  PcRole,
  Phone,
  PhonePairing,
  PutPc,
  SitePairingCode,
  SitePc,
  SiteSettings,
  QueuedRestore,
  RemoteAccess,
  RemoteAccessSettings,
  ScheduledExport,
  SiteApiKey,
  SiteBackupsPut,
  SiteStorage,
  StorageAdd,
  StorageChange,
  CloudLibrary,
  StorageChanged,
  StorageDriveFinish,
  StorageHoldSet,
  StorageRecoveryFile,
  SiteAuditEntry,
  SiteDevice,
  SiteLinkNeed,
  OffSiteJoin,
  OffSiteJoinMade,
  SiteEvent,
  SiteMembership,
  SiteSession,
  SiteStatus,
  SiteUser,
} from "$protocol";
import { ApiRequestError, errorText, untilBack } from "@vesper/client";
import { SiteAdmin, keysOf, type Acked, type Alert, type SiteClient } from "@vesper/client/site";
import { CodexAdmin } from "./codexAdmin";
import { serverProblems, type Covered } from "../pages/site/faults";
import { RECENT_EVENTS, withSiteEvent } from "../pages/site/logic";
import { afterRestartRead, type LinkRestart } from "../pages/site/remoteAccess";
import type { SetupActions } from "./setup.svelte";

export class SitePageState extends SiteAdmin {
  devices = $state.raw<SiteDevice[]>([]);
  /** The alerts somebody acknowledged, the newest first, and their keys. Not read: none, so
   *  everything shows as open. */
  acknowledged = $state.raw<AcknowledgedAlert[]>([]);
  acked: Acked = $derived(new Set(this.acknowledged.map((a) => a.key)));
  /** What the site needs of a machine's link (null: the site's link doesn't run here). */
  linkNeed = $state.raw<SiteLinkNeed | null>(null);
  /** Off-site join tokens (admins), and the one just made: its token is shown this once and
   *  kept only here, until the admin closes it. */
  offSiteJoins = $state.raw<OffSiteJoin[]>([]);
  madeOffSite = $state.raw<OffSiteJoinMade | null>(null);
  joinRequests = $state.raw<JoinRequestInfo[]>([]);
  pairings = $state.raw<PairingRequest[]>([]);
  joinCode = $state.raw<JoinCodeInfo | null>(null);
  /** When `joinCode` was read (its `expiresInSeconds` counts from then). */
  joinCodeAt = $state(0);
  events = $state.raw<SiteEvent[]>([]);
  apiKeys = $state.raw<SiteApiKey[]>([]);
  users = $state.raw<SiteUser[]>([]);
  audit = $state.raw<SiteAuditEntry[]>([]);
  /** The site settings (admins only: null when this window may not read them). */
  settings = $state.raw<SiteSettings | null>(null);
  /** The site's PCs, one row each. */
  pcs = $state.raw<SitePc[]>([]);
  /** The site's phones, archived ones too. */
  phones = $state.raw<Phone[]>([]);
  /** The server's rolling pairing code (admins), and the one-time codes waiting. */
  pairingCode = $state.raw<SitePairingCode | null>(null);
  mintedCodes = $state.raw<SitePairingCode[]>([]);
  /** When the codes were read (their `expiresInSeconds` count from then). */
  codesAt = $state(0);
  /** The one-time code made last in this window (shown large until it is used or ends). */
  newCodeId = $state<number | null>(null);
  restores = $state.raw<QueuedRestore[]>([]);
  exportStatus = $state.raw<CodexExportStatus | null>(null);
  scheduled = $state.raw<ScheduledExport[]>([]);
  storage = $state.raw<CodexStorage | null>(null);
  /** Remote access (the site's server only; read by every PC, changed by admins). */
  remoteAccess = $state.raw<RemoteAccess | null>(null);
  /** Cloud backup (the site's server only; admins only: null, its refusal in `problems`). */
  cloudBackup = $state.raw<CloudBackup | null>(null);
  /** The media library in the cloud (admins; the site's server only). */
  cloudLibrary = $state.raw<CloudLibrary | null>(null);
  /** Devices opens this server's services (Overview asked for them). */
  showServices = $state(false);
  /** Devices opens this machine's details (its `Machine.key`; Overview asked for it). */
  showDevice = $state<string | null>(null);
  /** The storage locations (admins). */
  locations = $state.raw<SiteStorage | null>(null);

  override reset() {
    super.reset();
    this.devices = [];
    this.acknowledged = [];
    this.linkNeed = null;
    this.offSiteJoins = [];
    this.madeOffSite = null;
    this.joinRequests = [];
    this.pairings = [];
    this.joinCode = null;
    this.events = [];
    this.apiKeys = [];
    this.users = [];
    this.audit = [];
    this.settings = null;
    this.pcs = [];
    this.phones = [];
    this.pairingCode = null;
    this.mintedCodes = [];
    this.codesAt = 0;
    this.newCodeId = null;
    this.restores = [];
    this.exportStatus = null;
    this.scheduled = [];
    this.storage = null;
    this.remoteAccess = null;
    this.cloudBackup = null;
    this.cloudLibrary = null;
    this.locations = null;
    this.linkRestart = null;
    this.restarting = new Set();
    this.quiet = false;
    if (this.shown) void this.loadAll();
  }

  /** The page opened: load everything it shows. */
  open() {
    this.shown = true;
    void this.loadAll();
  }
  close() {
    this.shown = false;
  }

  async loadAll() {
    await Promise.all([
      this.loadStatus(),
      this.loadSettings(),
      this.loadPcs(),
      this.loadPairingCodes(),
      this.loadDevices(),
      this.loadPhones(),
      this.loadJoin(),
      this.loadJoinCode(),
      this.loadEvents(),
      this.loadSecurity(),
      this.loadBackups(),
      this.loadExport(),
      this.loadStorage(),
      this.loadRemoteAccess(),
      this.loadCloudBackup(),
      this.loadLocations(),
    ]);
  }

  /** The settings (admins): quietly null for a window that may not read them. */
  async loadSettings() {
    const s = this.client();
    const conn = this.host.rest();
    if (!s) return;
    try {
      const v = await s.settings();
      if (this.host.rest() === conn) this.settings = v;
    } catch {
      if (this.host.rest() === conn) this.settings = null;
    }
  }
  protected override async sessionChanged() {
    await Promise.all([this.loadStatus(), this.loadSettings()]);
  }
  protected override async codexBoxUsed() {
    await Promise.all([this.loadBackups(), this.loadExport()]);
  }
  override async lock() {
    // A new off-site join token is shown only until then: never again after an unlock.
    this.madeOffSite = null;
    await super.lock();
  }
  loadPcs = () => this.read("pcs", this.client()?.pcs(), (v) => (this.pcs = v));
  loadPhones = () => this.read("phones", this.client()?.phones(), (v) => (this.phones = v));
  /** The rolling code and the one-time codes (admins; a refusal is kept in `problems.codes`). */
  async loadPairingCodes() {
    const s = this.client();
    if (!s) return;
    await Promise.all([
      this.read("codes", s.pairingCode(), (v) => (this.pairingCode = v)),
      this.read("offSiteJoins", s.offSiteJoins(), (v) => (this.offSiteJoins = v)),
      this.read("mintedCodes", s.pairingCodes(), (v) => {
        this.mintedCodes = v;
        if (this.newCodeId !== null && !v.some((c) => c.id === this.newCodeId)) this.newCodeId = null;
      }),
    ]);
    this.codesAt = Date.now();
  }
  loadDevices = () =>
    Promise.all([
      this.read("devices", this.client()?.devices(), (v) => (this.devices = v)),
      this.loadAcknowledged(),
      this.loadLinkNeed(),
    ]);
  loadAcknowledged = () => this.read("acknowledged", this.client()?.acknowledged(), (v) => (this.acknowledged = v));
  /** The site's need of a link; quietly none where the site's link doesn't run. */
  async loadLinkNeed() {
    const s = this.client();
    if (!s) return;
    const conn = this.host.rest();
    try {
      const v = await s.linkNeed();
      if (this.host.rest() === conn) this.linkNeed = v;
    } catch {
      if (this.host.rest() === conn) this.linkNeed = null;
    }
  }
  loadJoin = () =>
    Promise.all([
      this.read("joinRequests", this.client()?.joinRequests(), (v) => (this.joinRequests = v)),
      this.read("pairings", this.client()?.pairings(), (v) => (this.pairings = v)),
    ]);
  async loadJoinCode() {
    const s = this.client();
    if (!s) return;
    try {
      const c = await s.joinCode();
      this.joinCode = c;
      this.joinCodeAt = Date.now();
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 404) this.joinCode = null;
    }
  }
  loadEvents = () => this.read("events", this.client()?.events(RECENT_EVENTS), (v) => (this.events = v));
  loadSecurity = () =>
    Promise.all([
      this.read("apiKeys", this.client()?.apiKeys(), (v) => (this.apiKeys = v)),
      this.read("users", this.client()?.users(), (v) => (this.users = v)),
      this.read("audit", this.client()?.audit(100), (v) => (this.audit = v)),
    ]);
  override async loadBackups() {
    await Promise.all([super.loadBackups(), this.read("restores", this.codexBoxQuiet((c) => c.restores()), (v) => (this.restores = v))]);
  }
  loadExport = () =>
    Promise.all([
      this.read("export", this.codexBoxQuiet((c) => c.exportStatus()), (v) => (this.exportStatus = v)),
      this.read("scheduled", this.codexBoxQuiet((c) => c.scheduled()), (v) => (this.scheduled = v)),
    ]);
  loadStorage = () => {
    const r = this.host.rest();
    return this.read("storage", r ? new CodexAdmin(r).storage() : undefined, (v) => (this.storage = v));
  };

  /** Remote access: only the site's server has it (elsewhere nothing is read). */
  loadRemoteAccess = async () => {
    const restart = this.linkRestart;
    if (this.status && !this.status.running) {
      // The Site Manager isn't running: a restart that started it again is a read that
      // fails, so after RESTART_MAX_MS the tab shows the state and its error (bug run 4).
      if (restart) {
        this.linkRestart = afterRestartRead(restart, false, Date.now());
        if (!this.linkRestart) {
          const why = this.status.error ? `: ${this.status.error}` : "";
          this.problems = { ...this.problems, remoteAccess: `The site didn't start again${why}` };
        }
      }
      return;
    }
    const p = this.client()?.remoteAccess();
    if (!restart || !p) return this.read("remoteAccess", p, (v) => (this.remoteAccess = v));
    // The site's link restarting (a change of the public addresses or the router): a read that
    // fails is the restart itself, shown as "Restarting…", never as a problem.
    const conn = this.host.rest();
    let ok = false;
    try {
      const v = await p;
      if (this.host.rest() !== conn) return;
      this.remoteAccess = v;
      ok = true;
    } catch {
      if (this.host.rest() !== conn) return;
    }
    if (this.linkRestart !== restart) return;
    this.linkRestart = afterRestartRead(restart, ok, Date.now());
    if (ok && this.problems.remoteAccess) {
      const next = { ...this.problems };
      delete next.remoteAccess;
      this.problems = next;
    }
    // Over without a working read (it didn't come back): read again, showing why.
    if (!ok && !this.linkRestart) void this.loadRemoteAccess();
  };

  /** Cloud backup: only the site's server has it, and only admins read it. */
  loadCloudBackup = async () => {
    if (this.status && !this.status.running) return;
    return this.read("cloudBackup", this.client()?.cloudBackup(), (v) => (this.cloudBackup = v));
  };

  /** Applies the cloud backup setting (admins). True when applied. */
  async saveCloudBackup(body: CloudBackupPut): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const r = await this.admin("Saving cloud backup", () => s.putCloudBackup(body));
    if (r) this.cloudBackup = r;
    else void this.loadCloudBackup();
    return !!r;
  }

  /** "Back up now" (admins). */
  async cloudBackupNow(): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const r = await this.admin("Starting the backup", () => s.cloudBackupNow());
    if (r) this.cloudBackup = r;
    return !!r;
  }

  /** "Test my backup" (admins): every copy, or one machine's, read back. True when started. */
  async cloudBackupVerify(machine?: string): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const r = await this.admin("Starting the check", () => s.cloudBackupVerify(machine ? { machine } : {}));
    if (r) this.cloudBackup = r;
    return !!r;
  }

  /** The site's scheduled backups (admins). True when applied. */
  async saveSiteBackups(body: SiteBackupsPut): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const r = await this.admin("Saving the site's backups", () => s.putSiteBackups(body));
    if (r) this.cloudBackup = r;
    return !!r;
  }

  /** The media library in the cloud: only the site's server has it, and only admins read it. */
  loadCloudLibrary = async () => {
    if (this.status && !this.status.running) return;
    return this.read("cloudLibrary", this.client()?.cloudLibrary(), (v) => (this.cloudLibrary = v));
  };

  /** A change of it (admins). True when done. */
  async cloudLibraryChange(what: string, run: (s: SiteClient) => Promise<CloudLibrary>): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const r = await this.admin(what, () => run(s));
    if (r) this.cloudLibrary = r;
    else void this.loadCloudLibrary();
    return !!r;
  }

  /** The storage locations: only the site's server has them, and only admins read them. */
  loadLocations = async () => {
    if (this.status && !this.status.running) return;
    return this.read("locations", this.client()?.storage(), (v) => (this.locations = v));
  };

  /** A change of the storage (admins): the list as the server then has it. */
  private async storageChange<T extends SiteStorage | StorageChanged>(what: string, run: (s: SiteClient) => Promise<T>): Promise<T | null> {
    const s = this.client();
    if (!s) return null;
    const r = await this.admin(what, () => run(s));
    if (!r) return null;
    this.locations = "storage" in r ? r.storage : r;
    return r;
  }

  /** A new location; its id, or null when refused. */
  addLocation = async (body: StorageAdd) => (await this.storageChange("Adding the storage", (s) => s.addLocation(body)))?.id ?? null;
  changeLocation = async (id: string, body: StorageChange) => !!(await this.storageChange("Changing the storage", (s) => s.putLocation(id, body)));
  removeLocation = async (id: string) => !!(await this.storageChange("Removing the storage", (s) => s.removeLocation(id)));
  testLocation = async (id: string) => !!(await this.storageChange("Testing the storage", (s) => s.testLocation(id)));
  /** Transfers paused by themselves during a service, or not. */
  autoPauseStorage = async (on: boolean) => !!(await this.storageChange("Changing the automatic pause", (s) => s.storageAutoPause(on)));
  holdStorage = async (body: StorageHoldSet) => !!(await this.storageChange("Changing the pause", (s) => s.storageHold(body)));
  /** Google Drive's sign-in, step 2: the location's id, or null when refused. */
  driveFinish = async (body: StorageDriveFinish) => (await this.storageChange("Signing in to Google Drive", (s) => s.driveFinish(body)))?.id ?? null;

  /** Google Drive's sign-in, step 1: Google's page (admins), or null. */
  async driveStart(): Promise<string | null> {
    const s = this.client();
    if (!s) return null;
    return (await this.admin("Opening Google's sign-in", () => s.driveStart()))?.url ?? null;
  }

  /** The recovery file (admins), or null. */
  async storageRecovery(passphrase: string): Promise<StorageRecoveryFile | null> {
    const s = this.client();
    if (!s) return null;
    return (await this.admin("Making the recovery file", () => s.storageRecovery(passphrase))) ?? null;
  }

  /** A restart of the site's link that the last remote access change started, until a read
   *  shows it back (`RemoteAccess.restarting`; [`afterRestartRead`]). */
  linkRestart = $state.raw<LinkRestart | null>(null);

  /**
   * Applies remote access (admins): the Site Manager's setting at once (the site's link
   * starts again only when the public addresses or the router's address changed). True when
   * applied; otherwise the notice says why and the settings are read again (another admin's
   * change shows).
   */
  async saveRemoteAccess(body: RemoteAccessSettings): Promise<boolean> {
    const s = this.client();
    if (!s) return false;
    const rev = this.remoteAccess?.settings.revision ?? null;
    const r = await this.admin("Applying remote access", () => s.putRemoteAccess(body, rev));
    if (r) {
      this.remoteAccess = r;
      this.linkRestart = r.restarting ? { since: Date.now(), failed: false } : null;
      return true;
    }
    void this.loadRemoteAccess();
    return false;
  }

  override siteChanged(parts: string[]) {
    super.siteChanged(parts);
    if (!this.shown) return;
    if (parts.includes("status") || parts.includes("membership") || parts.includes("session")) {
      void this.loadStatus();
      void this.loadSettings();
    }
    if (parts.includes("pcs")) void this.loadPcs();
    if (parts.includes("pairingCodes")) void this.loadPairingCodes();
    if (parts.includes("devices")) void this.loadDevices();
    else if (parts.includes("alerts")) void this.loadAcknowledged();
    if (parts.includes("phones")) void this.loadPhones();
    if (parts.includes("joinRequests") || parts.includes("pairings")) void this.loadJoin();
    if (parts.includes("pairings")) void this.loadPcs();
    if (parts.includes("joinCodes")) {
      void this.loadJoinCode();
      void this.read("offSiteJoins", this.client()?.offSiteJoins(), (v) => (this.offSiteJoins = v));
    }
    if (parts.includes("apiKeys") || parts.includes("users")) void this.loadSecurity();
    if (parts.includes("remoteAccess")) void this.loadRemoteAccess();
    if (parts.includes("cloudBackup")) void this.loadCloudBackup();
    if (parts.includes("storage")) void this.loadLocations();
  }

  /** A `siteEvent`: "Recently" gets it at once (no refetch). */
  siteEvent(e: SiteEvent) {
    if (this.shown) this.events = withSiteEvent(this.events, e);
  }

  /** The socket came back: what happened meanwhile wasn't sent, so read the lists again. */
  reconnected() {
    if (this.shown) void this.loadAll();
  }

  /** The servers whose Core restarts now, as asked for here, by device (`""`: the server
   *  connected to, without one). */
  private restarting = $state.raw<ReadonlySet<string>>(new Set());
  /** That server's Core restarts: "Restarting…" until it answers again, no error. */
  coreRestarts = (fingerprint: string | null) => this.restarting.has(fingerprint ?? "");
  /** The server took the restart of its Core: follows it until it is back. */
  async coreRestarted(fingerprint: string | null): Promise<void> {
    const key = fingerprint ?? "";
    const conn = this.host.rest();
    this.restarting = new Set([...this.restarting, key]);
    const own = !fingerprint || fingerprint === this.status?.idnNode.fingerprint;
    if (own) this.quiet = true;
    await untilBack(async () => this.host.rest() !== conn || !!(await this.client()?.services(fingerprint))?.reachable);
    if (this.host.rest() !== conn) return;
    this.restarting = new Set([...this.restarting].filter((k) => k !== key));
    if (!own) return;
    this.quiet = false;
    this.reconnected();
  }

  codexChanged(parts: string[]) {
    if (!this.shown) return;
    if (parts.includes("backups") || parts.includes("restores")) void this.loadBackups();
    if (parts.includes("collections") || parts.includes("status")) void this.loadStorage();
    if (parts.includes("exports")) void this.loadExport();
  }

  async newCode() {
    const s = this.client();
    if (!s) return;
    const c = await this.admin("Making a site code", () => s.newJoinCode());
    if (c) {
      this.joinCode = c;
      this.joinCodeAt = Date.now();
      void this.loadEvents();
    }
  }

  // ------------------------------------------------------------ site access

  /** Makes a one-time pairing code that gives `role`; it is shown large until used. */
  async mintCode(role: PcRole) {
    const s = this.client();
    if (!s) return;
    const c = await this.admin(`Making a one-time ${role === "admin" ? "Admin" : "Operator"} code`, () => s.mintPairingCode(role));
    if (c?.id !== undefined) this.newCodeId = c.id;
    await this.loadPairingCodes();
  }

  /** Makes an off-site join token; it is shown once (`madeOffSite`). */
  async makeOffSiteJoin(name: string, hours: number) {
    const s = this.client();
    if (!s) return;
    const made = await this.admin("Making an off-site join token", () => s.makeOffSiteJoin({ name: name.trim() || undefined, hours }));
    if (made) this.madeOffSite = made;
    void this.read("offSiteJoins", s.offSiteJoins(), (v) => (this.offSiteJoins = v));
  }

  /** Takes an unused off-site join token back. */
  revokeOffSiteJoin = (j: OffSiteJoin) =>
    this.act("Taking the off-site join token back", (s) => s.revokeOffSiteJoin(j.id), async () => {
      if (this.madeOffSite?.join.id === j.id) this.madeOffSite = null;
      const s = this.client();
      await this.read("offSiteJoins", s?.offSiteJoins(), (v) => (this.offSiteJoins = v));
    });

  /** Takes a one-time code back. */
  cancelCode = (c: SitePairingCode) => (c.id === undefined ? Promise.resolve(false) : this.act("Taking the code back", (s) => s.cancelPairingCode(c.id as number), () => this.loadPairingCodes()));

  /** A new phone (operators too) or a phone's new code: its pairing code, shown this once.
   *  Null when refused. */
  async phoneCode(what: string, run: (s: SiteClient) => Promise<PhonePairing>): Promise<PhonePairing | null> {
    const s = this.client();
    if (!s) return null;
    const made = await this.admin(what, () => run(s));
    await this.loadPhones();
    return made ?? null;
  }

  /** Acknowledges alerts (admins): these, and everything wrong on `servers`, which are asked
   *  first. */
  acknowledge = ({ alerts, servers }: Covered) =>
    this.act(
      "Acknowledging",
      async (s) => {
        const said = servers.map(async ({ fingerprint, name }): Promise<Alert[]> => {
          const all = serverProblems(fingerprint, await s.faults(fingerprint));
          // (Infos aren't counted, so they aren't what was acknowledged.)
          return all.filter((p) => p.level !== "info").map((p) => ({ ...p, machine: name }));
        });
        for (const a of [...alerts, ...(await Promise.all(said)).flat()])
          for (const key of keysOf(a)) if (!this.acked.has(key)) await s.acknowledge({ key, text: a.text, machine: a.machine });
      },
      this.afterAcknowledge,
    );
  /** Takes that back: the alert shows as open again (admins). */
  undoAcknowledge = (keys: string[]) =>
    this.act(
      "Undoing",
      async (s) => {
        for (const key of keys) await s.undoAcknowledge(key);
      },
      this.afterAcknowledge,
    );
  private afterAcknowledge = () => Promise.all([this.loadDevices(), this.loadEvents()]);

  /** Renames a PC (its keys with it) or changes its role. A key the server couldn't rename
   *  keeps its old name: a warning says so (the PC is renamed anyway). */
  putPc = (pc: SitePc, body: PutPc, what: string) =>
    this.act(
      what,
      async (s) => {
        const out = await s.putPc(pc.id, body);
        const kept = out.keysNotRenamed ?? [];
        if (kept.length) this.notice("warning", keysKeptText(out.name, kept), "site:pcKeys");
      },
      () => Promise.all([this.loadPcs(), this.loadStatus(), this.loadSecurity()]),
    );

  /** Removes a PC (the caller confirmed): every key of it is revoked. */
  removePc = (pc: SitePc) => this.act(`Removing ${pc.name}`, (s) => s.removePc(pc.id), () => Promise.all([this.loadPcs(), this.loadSecurity()]));

  /** Approves a PC waiting to pair, with its role. */
  approvePairing = (p: PairingRequest, role: PcRole) =>
    this.act(`Approving ${p.client}`, (s) => s.approvePairing(p.id, role), () => Promise.all([this.loadJoin(), this.loadPcs(), this.loadEvents()]));

  /** Sets or changes the admin password (`current` when one is set). True when it was set. */
  async setAdminPassword(current: string | null, password: string): Promise<true | string> {
    const s = this.client();
    if (!s) return "Not connected";
    try {
      await s.setAdminPassword({ ...(current ? { current } : {}), password });
      void this.loadSettings();
      return true;
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 401) return "The admin password it has now isn't that.";
      if (e instanceof ApiRequestError && e.status === 429) return "Too many wrong passwords: wait a minute and try again.";
      if (e instanceof ApiRequestError && e.status === 403) {
        if (await this.unlockFor(e)) return this.setAdminPassword(current, password);
        return errorText(e);
      }
      return errorText(e);
    }
  }

  // ------------------------------------------------------------ the setup (wizard)

  /**
   * Finishes the site's setup (`POST /site/setup`): its access setup and the admin password,
   * and the site counts as set up. True when done, else what went wrong, in words.
   */
  async finishSetup(body: FinishSetup): Promise<true | string> {
    const s = this.client();
    if (!s) return "Not connected";
    try {
      this.status = await s.finishSetup(body);
      void this.loadSettings();
      return true;
    } catch (e) {
      if (e instanceof ApiRequestError && e.status === 400) return `The admin password isn't right: ${errorText(e)}`;
      return errorText(e);
    }
  }

  /** Step 1 of the setup: names the library (the collection this server shows). */
  async nameLibrary(name: string): Promise<true | string> {
    const r = this.host.rest();
    const id = this.host.codex()?.collection;
    if (!r || !id) return "This server has no library to name.";
    try {
      const c = new CodexAdmin(r);
      const cur = await c.collection(id);
      if (cur.collection.name !== name) await c.updateCollection(id, { name }, cur.revision);
      return true;
    } catch (e) {
      return errorText(e);
    }
  }

  /** What the setup wizard asks of the server. */
  setupActions(): SetupActions {
    return { nameLibrary: (n) => this.nameLibrary(n), finish: (b) => this.finishSetup(b) };
  }

  /** Takes the setup over from the PC that held it (admins). */
  takeOverSetup = () => this.act("Taking over the setup", async (s) => (this.status = await s.takeOverSetup()));
}

/** The warning after a PC's rename when some of its keys kept their old names. */
export function keysKeptText(name: string, kept: string[]): string {
  const n = kept.length;
  return `${name} is renamed, but ${n === 1 ? "one of its keys keeps" : `${n} of its keys keep`} the old name (${kept.join("; ")}). The keys go on working.`;
}
