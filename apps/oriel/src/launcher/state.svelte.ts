// The Launcher window's state (Svelte 5 runes): what the Launcher's local API answered (the
// overview, this PC's machine view, the sites on the network), the setup's answers, the tabs,
// and every action of the window. A port of the hand-written window: the same screens, the
// same calls. The products come through the shared machine state (`@vesper/client/site`)
// on the Launcher's API (`launcherMachineSource`), as Vesper Site Manager's Server Status page
// reads them through the site's server.

import type { CatalogueProduct, UpdateOutcome } from "$protocol";
import { MachineState } from "@vesper/client/site";
import { LauncherApi, LauncherError } from "./api";
import * as L from "./logic";
import { launcherMachineSource } from "./machineSource";
import type { CloudForm, Diagnostics, FoundSite, MachineView, Overview, Review, RestoreCloud, RestoreFile, RunView } from "./types";

export type Tab = "products" | "diag" | "logs" | "pc";

/** The setup's state: its answers and where it is. */
export interface Wizard {
  manage: boolean;
  step: L.StepId;
  role: string;
  conn: string;
  op: string;
  siteMode: string;
  siteName: string;
  typeOpen: boolean;
  typed: string;
  siteCode: string;
  /** The backup to set this PC up from: the file picked, its passphrase, and what the Launcher found in it. */
  backup: File | null;
  backupPass: string;
  backupInfo: RestoreFile | null;
  /** Or from the cloud copies: how they are reached, what was typed, and that the Launcher took it. */
  backupFrom: "cloud" | "file";
  cloud: CloudForm;
  cloudInfo: RestoreCloud | null;
  /** The address pasted back after Google's page. */
  googlePasted: string;
  backupError: string;
  backupBusy: boolean;
  over: Record<string, boolean>;
  source: string;
  otherOpen: boolean;
  files: { name: string; ok?: boolean; busy?: boolean; text: string }[];
  uploading: boolean;
  review: Review | null;
  reviewError: string;
  reviewKey: string;
  warnOk: boolean;
  detailsOpen: boolean;
  way: string;
  code: string;
  error: string;
  busy: boolean;
  joinedBy: string;
  pcName: string | null;
  putAt: number;
  prevAt: string | null | undefined;
  pick: number;
}

export function newSetup(manage: boolean, step?: L.StepId): Wizard {
  return {
    manage,
    step: step ?? (manage ? "review" : "role"),
    role: "",
    conn: "",
    op: "",
    siteMode: "",
    siteName: "",
    typeOpen: false,
    typed: "",
    siteCode: "",
    backup: null,
    backupPass: "",
    backupInfo: null,
    backupFrom: "cloud",
    cloud: { by: "recovery", file: null, filePass: "", pass: "", sitePass: "", location: "", folder: "", endpoint: "", region: "", bucket: "", accessKey: "", secretKey: "", host: "", share: "", user: "", password: "", path: "" },
    cloudInfo: null,
    googlePasted: "",
    backupError: "",
    backupBusy: false,
    over: {},
    source: "",
    otherOpen: false,
    files: [],
    uploading: false,
    review: null,
    reviewError: "",
    reviewKey: "",
    warnOk: false,
    detailsOpen: false,
    way: "ask",
    code: "",
    error: "",
    busy: false,
    joinedBy: "",
    pcName: null,
    putAt: 0,
    prevAt: undefined,
    pick: 0,
  };
}

/** Where the install comes from, in words. */
export const SOURCE_WORDS: Record<string, string> = {
  auto: "your church's server, or Vesper's official releases",
  site: "your church's server",
  internet: "Vesper's official releases on the internet",
  file: "the files you chose",
};

/** A code shown for a while: `{code, until}`, `{error}` or `{loading}`. */
export interface Code {
  open?: boolean;
  code?: string;
  until?: number;
  error?: string;
  loading?: boolean;
}

interface CardUi {
  asking?: boolean;
  busy?: string;
  dismissed?: boolean;
  /** "Install now" was chosen here: a failure is then shown as one. */
  tried?: boolean;
}

/** What the setup sends (`PUT /machine`, `POST /machine/review`). */
export interface Choice {
  role: string;
  products: Record<string, boolean>;
  site: Record<string, string | undefined>;
  source?: string;
}

/** How often the window reads the Launcher again (ms). */
export const POLL_MS = 2000;

export class LauncherState {
  ov = $state.raw<Overview | null>(null);
  machine = $state.raw<MachineView | null>(null);
  /** The sites on the network: null (not looked), "looking", or the list. */
  sites = $state.raw<FoundSite[] | "looking" | null>(null);
  view = $state<"main" | "setup">("main");
  tab = $state<Tab>("products");
  /** The setup was closed this time. */
  dismissed = false;
  toast = $state("");
  dialog = $state<{ kind: "leave" } | null>(null);
  diag = $state<{ data: Diagnostics | null; running: boolean; error: string; copied: boolean }>({ data: null, running: false, error: "", copied: false });
  logs = $state({ product: "", text: "", loading: false });
  add = $state<{ open: boolean; list: CatalogueProduct[] | null; error: string; busy: string }>({ open: false, list: null, error: "", busy: "" });
  manageOpen = $state(false);
  /** The name for this PC being edited in This PC (null: not edited). */
  pcEdit = $state<string | null>(null);
  /** The code for the next PC (Done, after a new site). */
  nextPc = $state<Code | null>(null);
  /** A site join code for a next PC that is a server. */
  nextServer = $state<Code>({ open: false });
  /** "Check for updates" in This PC. */
  checking = $state<{ busy?: boolean; text?: string } | null>(null);
  cardUi = $state<Record<string, CardUi>>({});
  wz = $state<Wizard | null>(null);
  /** The admin password's reset (This PC, on the server machine). */
  reset = $state({ password: "", again: "", busy: false, error: "", done: false });
  /** Ticks every second while a code counts down (its minutes). */
  now = $state(Date.now());
  /** The apps open in this session, as the tray app last said (`null`: it said nothing). */
  openApps = $state.raw<string[] | null>(null);

  /** This PC's products, through the shared machine state. */
  readonly products: MachineState;

  private toastTimer: ReturnType<typeof setTimeout> | undefined;
  private timer: ReturnType<typeof setInterval> | undefined;

  constructor(
    readonly api: LauncherApi = new LauncherApi(),
    /** In the tray app's window (`?in=tray`): links to other apps go through the tray app. */
    readonly inTray = false,
    private readonly clipboard: (text: string) => Promise<void> = copyText,
  ) {
    this.products = new MachineState(
      launcherMachineSource(api, (ov) => (this.ov = ov)),
      // (The window asks in the product's card, never in a dialog: `send`.)
      { confirm: async () => true, notice: (_l, t) => this.say(t) },
    );
  }

  // ---------- reading the Launcher ----------

  async lookForSites(): Promise<void> {
    this.sites = "looking";
    try {
      this.sites = L.sitesFound(await this.api.call<FoundSite[]>("GET", "/sites"));
    } catch {
      this.sites = [];
    }
  }

  get foundSites(): FoundSite[] {
    return Array.isArray(this.sites) ? this.sites : [];
  }

  async loadMachine(): Promise<void> {
    try {
      this.machine = await this.api.call<MachineView>("GET", "/machine");
    } catch {
      /* keep */
    }
  }

  async refresh(): Promise<void> {
    await this.products.load(false);
    if (!this.ov) return;
    if (this.view === "setup" || this.manageOpen || !this.machine || this.tab === "pc") await this.loadMachine();
    if (L.setupOpensItself(this.machine, this.ov) && this.view === "main" && !this.dismissed) this.openSetup();
  }

  /** Starts reading every two seconds (not while something is being typed or chosen). */
  start(busy: () => boolean = () => false): void {
    void this.refresh();
    this.timer = setInterval(() => {
      this.now = Date.now();
      if (!this.wz?.busy && !this.wz?.uploading && !this.dialog && !busy()) void this.refresh();
    }, POLL_MS);
  }

  stop(): void {
    clearInterval(this.timer);
    clearTimeout(this.toastTimer);
  }

  say(msg: string): void {
    this.toast = msg;
    clearTimeout(this.toastTimer);
    this.toastTimer = setTimeout(() => (this.toast = ""), 3500);
  }

  // ---------- the setup ----------

  /** The first-run setup, or (`manage`) Add or remove products: its review, install and done. */
  openSetup(step?: L.StepId, manage = false): void {
    const wz = newSetup(manage, step);
    if (this.machine?.role) wz.role = manage || step ? this.machine.role : "";
    this.wz = wz;
    this.view = "setup";
    if (this.sites === null) void this.lookForSites();
    void this.loadMachine();
  }

  closeSetup(): void {
    this.view = "main";
    this.dismissed = true;
    this.wz = null;
  }

  /** The two answers of the first step: those picked, else the suggested server with someone
   *  running services here. */
  answers(): { conn: string; operated: boolean } {
    const wz = this.wz;
    return { conn: wz?.conn || L.suggestedConn(this.foundSites.length), operated: wz?.op ? wz.op === "yes" : true };
  }

  /** The role: set directly (Add or remove products and a setup reopened keep the PC's), else
   *  from the answers. */
  roleNow(): string {
    if (this.wz?.role) return this.wz.role;
    const a = this.answers();
    return L.roleFor(a.conn, a.operated);
  }

  roleOffHere(id: string): boolean {
    return this.machine?.roles?.find((r) => r.id === id)?.available === false;
  }

  roleName(id: string | null | undefined): string {
    return this.machine?.roles?.find((r) => r.id === id)?.name ?? id ?? "";
  }

  /** The Vesper server is installed here (the machine view). */
  serverInstalled(): boolean {
    return !!this.machine?.products?.some((p) => p.key === "server" && p.installed);
  }

  /** The site name Add or remove products keeps: the one chosen here, else (a server an earlier
   *  Launcher set up) the site the server on this PC is in. */
  keptSiteName(): string {
    if (!this.wz?.manage) return "";
    return this.machine?.site?.name || (this.serverInstalled() ? L.siteName(this.ov) : "") || "";
  }

  /** A server's site: chosen in the site & library step, else what the first answer gives (Both
   *  joins the site found); Add or remove products keeps the site this PC has. */
  siteMode(): string {
    const wz = this.wz;
    return wz?.siteMode || (wz?.manage ? (this.machine?.site?.mode ?? "new") : L.siteModeFor(this.answers().conn));
  }

  /** The library follows the site: a new site keeps it here, a server joining one uses the
   *  site's; Add or remove products keeps the one this PC has. */
  library(): string {
    return this.wz?.manage ? L.siteLibrary(this.machine?.site) : this.siteMode() === "join" ? "site" : "here";
  }

  joinTarget(): FoundSite | null {
    const f = this.foundSites;
    const wz = this.wz;
    if (!wz) return null;
    if (wz.typeOpen || !f.length) {
      const t = wz.typed.trim();
      return t ? { host: t, url: t, name: t } : null;
    }
    return f[wz.pick] ?? f[0] ?? null;
  }

  unavailable(): string[] {
    return (this.machine?.products ?? []).filter((p) => !p.available).map((p) => p.key);
  }

  ticks(): { ticked: L.Ticked; defaults: Set<string> } {
    return L.ticked(this.machine?.roles, this.roleNow(), this.library(), this.wz?.over, this.unavailable());
  }

  /** What the setup sends (`PUT /machine`, `POST /machine/review`). */
  choice(): Choice {
    const role = this.roleNow();
    const { ticked, defaults } = this.ticks();
    // Add or remove products keeps the site as it is (also a display box finishing on the TV).
    const site: Record<string, string | undefined> = this.wz?.manage ? { ...(this.machine?.site ?? {}) } : {};
    if (L.isServerRole(role)) {
      site.mode = this.siteMode();
      if (site.mode === "new") site.name = this.wz?.siteName.trim() || this.keptSiteName() || undefined;
      else if (site.mode === "join") site.server = (this.wz?.manage && this.machine?.site?.server) || this.joinTarget()?.host;
      site.library = L.library(site.mode, ticked.codex);
    }
    const body: Choice = { role, products: L.overrides(ticked, defaults), site };
    if (this.wz?.source) body.source = this.wz.source;
    return body;
  }

  /** The name for this PC as the setup shows it (typed, else the Launcher's). */
  pcName(): string {
    return this.wz?.pcName ?? this.ov?.setup.machineName ?? "";
  }

  /** Saves a name typed in the setup (before this PC installs or asks to join, so the site sees it). */
  async savePcName(): Promise<void> {
    if (this.wz?.pcName == null) return;
    const n = this.wz.pcName.trim();
    if (n !== this.ov?.setup.machineName) await this.api.call("PUT", "/setup", { machineName: n });
  }

  /** The code for the next PC (Done, after a new site): asked of the server here, again once it ran out. */
  async loadNextPc(): Promise<void> {
    this.nextPc = { loading: true };
    try {
      const c = await this.api.call<{ code: string; expiresInSeconds: number }>("GET", "/pairing-code");
      this.nextPc = { code: c.code, until: Date.now() + c.expiresInSeconds * 1000 };
    } catch (e) {
      this.nextPc = { error: errText(e) };
    }
  }

  /** A site join code for the next PC when it is another server: made by the server here only
   *  when asked (a new one takes back the one before), never by itself. */
  async loadNextServer(): Promise<void> {
    this.nextServer = { open: true, loading: true };
    try {
      const c = await this.api.call<{ code: string; expiresInSeconds: number }>("POST", "/site-join-code", {});
      this.nextServer = { open: true, code: c.code, until: Date.now() + c.expiresInSeconds * 1000 };
    } catch (e) {
      this.nextServer = { open: true, error: errText(e) };
    }
  }

  toggleNextServer(): void {
    const ns = this.nextServer;
    if (ns.open) this.nextServer = { ...ns, open: false };
    else if (ns.code || ns.error) this.nextServer = { ...ns, open: true };
    else void this.loadNextServer();
  }

  /** The review of what the setup's choice changes (asked again when the choice changes). */
  async loadReview(): Promise<void> {
    const wz = this.wz;
    if (!wz) return;
    const c = this.choice();
    const key = JSON.stringify(c);
    if (key === wz.reviewKey) return;
    wz.reviewKey = key;
    try {
      const r = await this.api.call<Review>("POST", "/machine/review", c);
      if (this.wz === wz && wz.reviewKey === key) {
        wz.review = r;
        wz.reviewError = "";
      }
    } catch (e) {
      if (this.wz === wz && wz.reviewKey === key) {
        wz.review = null;
        wz.reviewError = errText(e);
      }
    }
  }

  /** The steps for the setup as it stands, and the step shown. */
  steps(): { order: L.StepId[]; idx: number } {
    const wz = this.wz;
    const order = L.stepOrder({ manage: wz?.manage, role: this.roleNow() });
    let step = wz?.step ?? "role";
    if (!order.includes(step)) step = order[Math.min(order.length - 1, 1)]!;
    return { order, idx: order.indexOf(step) };
  }

  /** The install step's phase: the run's, but "run" just after asking until it says it started,
   *  and "ready" in a first setup until something is asked. */
  installPhase(): L.RunPhase {
    const run = this.ov?.run;
    let phase = L.runPhase(run);
    const wz = this.wz;
    if (!wz) return phase;
    if (wz.putAt && run?.at === wz.prevAt && phase !== "run" && Date.now() - wz.putAt < 15000) phase = "run";
    if (!wz.putAt && !wz.manage) phase = "ready";
    return phase;
  }

  // what the setup's buttons do
  pickConn(v: string): void {
    const wz = this.wz!;
    Object.assign(wz, { conn: v, role: "", siteMode: "", over: {}, reviewKey: "", warnOk: false });
  }
  pickOp(v: string): void {
    Object.assign(this.wz!, { op: v, role: "", over: {}, reviewKey: "", warnOk: false });
  }
  pickSiteMode(v: string): void {
    Object.assign(this.wz!, { siteMode: v, reviewKey: "" });
  }
  /** The backup file or its passphrase changed: what was found in the last one no longer counts. */
  setBackup(change: { backup?: File | null; backupPass?: string }): void {
    Object.assign(this.wz!, change, { backupInfo: null, backupError: "" });
  }
  pickBackupFrom(from: "cloud" | "file"): void {
    Object.assign(this.wz!, { backupFrom: from, backupInfo: null, cloudInfo: null, backupError: "" });
  }
  /** Something typed about the cloud copies changed: what the Launcher took no longer counts. */
  setCloud(change: Partial<CloudForm>): void {
    const wz = this.wz!;
    Object.assign(wz.cloud, change);
    // (The choice between a recovery file's locations stays on the page while it is made.)
    if (!("location" in change)) wz.cloudInfo = null;
    wz.backupError = "";
  }
  /** The Launcher opens the recovery file, or takes the sign-in, and keeps it for the install. */
  async checkCloud(): Promise<void> {
    const wz = this.wz!;
    const c = { ...wz.cloud };
    if (!L.cloudReady(c)) return;
    wz.backupBusy = true;
    wz.backupError = "";
    try {
      const recovery = c.by === "recovery" ? L.base64(new Uint8Array(await c.file!.arrayBuffer())) : undefined;
      const info = await this.api.call<RestoreCloud>("POST", "/restore/cloud", L.cloudChoice(c, recovery));
      if (JSON.stringify({ ...wz.cloud, file: null }) === JSON.stringify({ ...c, file: null }) && wz.cloud.file === c.file) wz.cloudInfo = info;
    } catch (e) {
      wz.cloudInfo = null;
      wz.backupError = errText(e);
    } finally {
      wz.backupBusy = false;
    }
  }
  /** The address the browser ended on after Google's page, handed to the restore that waits for it. */
  async finishGoogle(): Promise<void> {
    const wz = this.wz!;
    if (!L.googleAddress(wz.googlePasted)) return;
    wz.error = "";
    try {
      const run = await this.api.call<RunView>("POST", "/restore/google", { url: wz.googlePasted.trim() });
      if (this.ov) this.ov = { ...this.ov, run };
      wz.googlePasted = "";
    } catch (e) {
      wz.error = errText(e);
    }
  }
  /** The Launcher opens the backup with its passphrase and keeps it for the install. */
  async checkBackup(): Promise<void> {
    const wz = this.wz!;
    const { backup, backupPass } = wz;
    if (!backup || !backupPass) return;
    wz.backupBusy = true;
    wz.backupError = "";
    try {
      const info = await this.api.call<RestoreFile>("POST", `/restore?file=${encodeURIComponent(backup.name)}`, backup, {
        "X-Vesper-Passphrase": btoa(String.fromCharCode(...new TextEncoder().encode(backupPass))),
        "Content-Type": "application/octet-stream",
      });
      // (Another file or passphrase since: that one is checked by itself.)
      if (wz.backup === backup && wz.backupPass === backupPass) wz.backupInfo = info;
    } catch (e) {
      wz.backupError = errText(e);
    } finally {
      wz.backupBusy = false;
    }
  }
  pickSite(i: number): void {
    Object.assign(this.wz!, { pick: i, typeOpen: false, error: "" });
  }
  tick(key: string): void {
    const wz = this.wz!;
    const { ticked } = this.ticks();
    wz.over = { ...wz.over, [key]: !ticked[key as keyof L.Ticked] };
  }

  back(): void {
    const wz = this.wz!;
    const { order, idx } = this.steps();
    if (wz.step === "install" && wz.putAt) {
      wz.putAt = 0;
      return;
    }
    wz.step = order[Math.max(0, idx - 1)]!;
    wz.error = "";
  }

  next(): void {
    const wz = this.wz!;
    if (wz.step === "role" && !wz.role) wz.role = this.roleNow();
    const { order, idx } = this.steps();
    wz.step = order[idx + 1] ?? wz.step;
    wz.error = "";
    wz.reviewKey = "";
  }

  /** Make these changes / Install: `PUT /machine` with the setup's choice. */
  async apply(): Promise<void> {
    const wz = this.wz!;
    try {
      await this.savePcName();
    } catch (e) {
      wz.error = errText(e);
      return;
    }
    const body: Record<string, unknown> = { ...this.choice() };
    if (wz.siteCode.trim() && L.isServerRole(body.role as string) && (body.site as { mode?: string }).mode === "join") body.code = L.codeDigits(wz.siteCode);
    if (wz.review?.needsConfirm) body.confirm = wz.warnOk;
    wz.busy = true;
    wz.error = "";
    wz.prevAt = this.ov?.run?.at;
    try {
      await this.api.call("PUT", "/machine", body);
      wz.putAt = Date.now();
      if (wz.step === "review") wz.step = "install";
    } catch (e) {
      wz.error = e instanceof LauncherError && e.code === "confirm" ? e.message.replace(/ Send it again.*$/, "") : errText(e);
    } finally {
      wz.busy = false;
    }
  }

  skipInstall(): void {
    const wz = this.wz!;
    const { order } = this.steps();
    wz.step = order[order.indexOf("install") + 1]!;
  }

  async retryRun(): Promise<void> {
    if (this.wz) {
      this.wz.putAt = Date.now();
      this.wz.prevAt = this.ov?.run?.at;
    }
    await this.api.call("POST", "/machine/run/retry", {});
  }

  async cancelRun(): Promise<void> {
    await this.api.call("POST", "/machine/run/cancel", {});
    if (this.wz) this.wz.putAt = 0;
  }

  /** Ask to join / Join with code. */
  async join(): Promise<void> {
    const wz = this.wz!;
    const t = this.joinTarget();
    if (!t) return;
    wz.busy = true;
    wz.error = "";
    try {
      await this.savePcName();
      await this.api.call("POST", "/setup/join", { server: t.url, code: wz.way === "code" ? L.codeDigits(wz.code) : null, siteName: t.site || null });
      if (wz.way === "code") wz.joinedBy = "code";
    } catch (e) {
      wz.error = errText(e);
    } finally {
      wz.busy = false;
    }
    if (this.ov && wz.joinedBy === "code") wz.step = "done";
  }

  async joinOnTv(): Promise<void> {
    await this.api.call("POST", "/setup/join", { onTv: true });
    this.wz!.joinedBy = "tv";
    this.wz!.step = "done";
  }

  async cancelJoin(): Promise<void> {
    await this.api.call("DELETE", "/setup/join");
  }

  /** Done: closes the setup (`oriel`: and starts Oriel). */
  async finish(oriel: boolean): Promise<void> {
    if (oriel) this.openApp("vesper-oriel");
    await this.api.call("PUT", "/setup", { done: true });
    this.view = "main";
    this.wz = null;
    this.dismissed = true;
    this.tab = "products";
  }

  async openOriel(): Promise<void> {
    if (!this.inTray) {
      this.say("Open Oriel from the Start menu or the app menu.");
      return;
    }
    this.openApp("vesper-oriel");
    this.say("Opening Oriel.");
  }

  /**
   * Launch / Open on an app's card: the tray app starts it in this person's session (the service
   * can't; one already open comes to the front) and tells the service how it went (`ov.opened`,
   * shown on the card). Only in the tray app's window: a browser has no tray app to ask.
   */
  openApp(product: string): void {
    if (!this.inTray || typeof location === "undefined") return;
    location.href = "/tray/do/launch?p=" + encodeURIComponent(product);
  }

  /**
   * The answer to an app's update waiting until the app is closed (the window's question): "Close
   * and update" (in the tray app's window the tray app then asks the app to close, as a person
   * would; the Launcher ends what is left after a short while, updates it and has it opened again)
   * or "Later" (not asked again until the update is started again).
   */
  async answerWaiting(product: string, answer: "closeAndUpdate" | "later"): Promise<void> {
    await this.api.call("POST", `/products/${encodeURIComponent(product)}/waiting`, { answer });
    if (answer === "closeAndUpdate" && this.inTray && typeof location !== "undefined") location.href = "/tray/do/close-app?p=" + encodeURIComponent(product);
  }

  /** "From a file": each installer with its .minisig, checked and stored by the Launcher. */
  async uploadFiles(list: File[]): Promise<void> {
    const wz = this.wz!;
    const { pairs, unsigned, stray } = L.pairSignatures(list);
    wz.files = [
      ...pairs.map((p) => ({ name: p.pkg.name, busy: true, text: "Checking…" })),
      ...unsigned.map((n) => ({ name: n, text: "Its .minisig file is missing" })),
      ...stray.map((n) => ({ name: n, text: "Its installer is missing" })),
    ];
    wz.uploading = true;
    for (const [i, p] of pairs.entries()) {
      try {
        const sig = btoa(unescape(encodeURIComponent(await p.sig.text())));
        const r = await this.api.call<{ product: string; version: string }>("POST", `/packages?file=${encodeURIComponent(p.pkg.name)}`, p.pkg, {
          "X-Vesper-Signature": sig,
          "Content-Type": "application/octet-stream",
        });
        wz.files[i] = { name: p.pkg.name, ok: true, text: `${r.product} ${r.version}: signed by Vesper` };
      } catch (e) {
        wz.files[i] = { name: p.pkg.name, text: errText(e) };
      }
    }
    wz.uploading = false;
    wz.reviewKey = "";
    void this.loadReview();
  }

  // ---------- the window ----------

  async openTab(v: Tab): Promise<void> {
    this.tab = v;
    if (typeof history !== "undefined") history.replaceState(null, "", v === "diag" ? "#diagnostics" : location.pathname + location.search);
    if (v === "pc" || v === "products") await this.loadMachine();
  }

  /** Start, Stop: through the shared machine state. */
  async startStop(product: string, act: "start" | "stop"): Promise<void> {
    this.cardUi[product] = { ...this.cardUi[product], busy: act === "start" ? "Starting…" : "Stopping…" };
    try {
      await this.products.send({ type: act, product });
    } finally {
      this.cardUi[product] = { ...this.cardUi[product], busy: undefined };
    }
  }

  /** Update now (to the newer version) or Go back to the version before. */
  async updateOrRollback(product: string, act: "update-now" | "rollback"): Promise<void> {
    const ov = this.ov;
    if (!ov) return;
    const p = ov.status.products.find((x) => x.product === product);
    this.cardUi[product] = { busy: act === "rollback" ? "Going back…" : "Updating…" };
    try {
      const version = ov.available[product];
      const o: UpdateOutcome | null =
        act === "rollback" ? await this.products.send({ type: "rollback", product }) : version ? await this.products.send({ type: "update", product, version }) : null;
      if (o) this.say(o.result === "installed" || (o.result === "rolledBack" && act === "rollback") ? `${p?.name ?? product} is on version ${o.to}.` : o.message);
    } finally {
      this.cardUi[product] = {};
    }
  }

  /**
   * "Install now" on an app the server here goes without (`run.missing`). The Launcher installs
   * it after its answer; while a service or a recording is on it asks first (`confirm`).
   */
  async installNow(product: string, confirm = false): Promise<void> {
    this.cardUi[product] = { busy: "Waiting" };
    try {
      const run = await this.api.call<RunView>("POST", `/products/${encodeURIComponent(product)}/install-now`, { confirm });
      if (this.ov) this.ov = { ...this.ov, run };
      this.cardUi[product] = { tried: true };
    } catch (e) {
      const ask = e instanceof LauncherError && e.code === "confirm";
      this.cardUi[product] = ask ? { asking: true } : {};
      if (!ask) throw e;
    }
  }

  async updateAll(): Promise<void> {
    for (const [p, version] of Object.entries(this.ov?.available ?? {})) {
      this.cardUi[p] = { busy: "Updating…" };
      try {
        await this.products.send({ type: "update", product: p, version });
      } finally {
        this.cardUi[p] = {};
      }
    }
  }

  async showLogs(product: string): Promise<void> {
    this.tab = "logs";
    this.logs.product = product;
    await this.loadLogs();
  }

  async loadLogs(): Promise<void> {
    this.logs.loading = true;
    try {
      this.logs.text = await this.api.text(`/products/${encodeURIComponent(this.logs.product)}/logs?lines=500`);
    } catch (e) {
      this.logs.text = errText(e);
    }
    this.logs.loading = false;
  }

  async copyLogs(): Promise<void> {
    await this.clipboard(this.logs.text);
    this.say("Copied the log. Paste it into a message for support.");
  }

  async runDiagnostics(): Promise<void> {
    this.diag.running = true;
    this.diag.error = "";
    this.diag.copied = false;
    try {
      this.diag.data = await this.api.call<Diagnostics>("GET", "/diagnostics");
    } catch (e) {
      this.diag.error = errText(e);
    } finally {
      this.diag.running = false;
    }
  }

  async copyDiagnostics(): Promise<void> {
    await this.clipboard(this.diag.data?.report ?? "");
    this.diag.copied = true;
  }

  async toggleManage(): Promise<void> {
    this.manageOpen = !this.manageOpen;
    if (this.manageOpen) await this.loadMachine();
  }

  /** One product added or removed: the review first (no questions: the PC keeps its role and its
   *  site; the other products stay as they are). */
  manage(key: string, on: boolean): void {
    const products = this.machine?.products;
    this.openSetup("review", true);
    this.wz!.over = L.manageOver(products, key, on);
  }

  async showManage(): Promise<void> {
    this.tab = "products";
    this.manageOpen = true;
    if (typeof history !== "undefined") history.replaceState(null, "", location.pathname + location.search);
    await this.loadMachine();
  }

  /** More apps…: what can be added (the shared machine state's catalogue). */
  async toggleAdd(): Promise<void> {
    this.add.open = !this.add.open;
    if (!this.add.open) return;
    this.add.list = null;
    this.add.error = "";
    await this.loadCatalogue();
  }

  private async loadCatalogue(): Promise<void> {
    try {
      this.add.list = await this.products.source.catalogue(this.ov?.setup.machineId ?? "");
    } catch (e) {
      this.add.error = errText(e);
    }
  }

  async addInstall(product: string, version: string): Promise<void> {
    this.add.busy = product;
    try {
      const o = await this.products.send({ type: "install", product, version });
      if (o && o.result !== "installed") this.add.error = o.message;
      else this.say(`Installed ${product} ${version}.`);
    } catch (e) {
      this.add.error = errText(e);
    } finally {
      this.add.busy = "";
    }
    await this.loadCatalogue();
  }

  async savePcNameEdit(): Promise<void> {
    const ov = this.ov;
    if (!ov) return;
    const n = (this.pcEdit ?? "").trim();
    await this.api.call("PUT", "/setup", { machineName: n === ov.setup.defaultMachineName ? null : n });
    this.pcEdit = null;
    this.say("Saved. The site sees the new name in a moment.");
  }

  async defaultPcName(): Promise<void> {
    await this.api.call("PUT", "/setup", { machineName: null });
    this.pcEdit = null;
    this.say("Saved.");
  }

  async setSetting(key: string, value: unknown): Promise<void> {
    try {
      const s = await this.api.call<Overview["settings"]>("PUT", "/settings", { [key]: value });
      if (this.ov && s) this.ov = { ...this.ov, settings: s };
      this.say("Saved.");
    } catch (e) {
      this.say(errText(e));
    }
  }

  async checkNow(): Promise<void> {
    this.checking = { busy: true };
    const names = Object.fromEntries((this.ov?.status.products ?? []).map((p) => [p.product, p.name]));
    const r = await this.api.raw("POST", "/check", {});
    const v = (r.data ?? {}) as { error?: { message?: string } } & Parameters<typeof L.checkWords>[0];
    this.checking = {
      text:
        r.status === 429
          ? (v?.error?.message ?? "")
          : r.ok
            ? L.checkWords(v, names).replace(" Open the Launcher to update.", " Update them on the Products tab.")
            : (v?.error?.message ?? ""),
    };
  }

  async leave(): Promise<void> {
    this.dialog = null;
    await this.api.call("DELETE", "/setup/join");
    this.say("This PC has left the site.");
  }

  /** Reset the admin password (This PC, on the server machine): asked twice, then passed to the
   *  server on this PC by the Launcher. */
  async resetAdminPassword(): Promise<boolean> {
    const r = this.reset;
    const bad = L.resetProblem(r.password, r.again);
    r.error = bad;
    r.done = false;
    if (bad) return false;
    r.busy = true;
    try {
      await this.api.call("POST", "/admin-password/reset", { password: r.password });
      this.reset = { password: "", again: "", busy: false, error: "", done: true };
      this.say("The admin password was reset.");
      return true;
    } catch (e) {
      r.error = errText(e);
      return false;
    } finally {
      r.busy = false;
    }
  }

  /** Runs a window action, saying what went wrong (the setup shows it in its own alert). */
  async act(fn: () => Promise<unknown> | unknown): Promise<void> {
    try {
      await fn();
    } catch (e) {
      if (this.view === "setup" && this.wz) this.wz.error = errText(e);
      else this.say(errText(e));
    }
    await this.refresh();
  }
}

function errText(e: unknown): string {
  return L.errorWords(e);
}

/** Copies to the clipboard (a text area where the clipboard API isn't allowed). */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const t = document.createElement("textarea");
    t.value = text;
    document.body.appendChild(t);
    t.select();
    document.execCommand("copy");
    t.remove();
  }
}
