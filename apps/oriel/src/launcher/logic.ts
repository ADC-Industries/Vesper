// The Launcher's screens: the logic they share, without the page (the window and the tray's
// flyout use it; logic.test.ts tests it). Everything here is a pure function of what the
// Launcher's local API answered.

import type { ErrorSite, LauncherLink, LauncherProduct, MachineHealth } from "$protocol";
import { ADMIN_PASSWORD_MIN, ago } from "@vesper/client/site";
import { siteRunHereText } from "@vesper/client";
import { LauncherError } from "./api";
import type { CheckView, CloudForm, FoundSite, IdnSitesView, MachineProduct, MissingApp, Overview, ProductProgress, ReleaseChannel, RoleOffer, RunView, SiteChoice } from "./types";

/** The products' tiles in the window and the flyout: letter and colour, by package ID. */
export const TILES: Record<string, [string, string]> = {
  "vesper-oriel": ["O", "#6E5CE6"],
  "vesper-site-manager": ["S", "#2E8C86"],
  "vesper-transept": ["T", "#8B4FD1"],
  "vesper-cantor": ["C", "#B0558F"],
  vesper: ["V", "#4C5BD4"],
  "vesper-mosaic-display": ["M", "#2F6FB8"],
  "vesper-launcher": ["L", "#3A3D46"],
  "vesper-idn-node": ["I", "#3A3D46"],
};
export const tile = (product: string, name?: string): [string, string] =>
  TILES[product] ?? [String(name || product || "?").charAt(0).toUpperCase(), "#3A3D46"];

export type StepId = "role" | "server" | "review" | "install" | "join" | "done";

/** The setup's step names. */
export const STEP_NAMES: Record<StepId, string> = { role: "This PC", server: "Site & library", review: "Review", install: "Install", join: "Join", done: "Done" };

/** Whether `role` runs the Vesper server here (it then has the site & library step). */
export const isServerRole = (role: string | null | undefined): boolean => role === "both" || role === "server";

/**
 * The setup's steps. The setup is a first-run helper: its questions suggest what to install,
 * then the PC joins its site. A server sets up its site in the site & library step and joins
 * it during the install; the others join after. `manage`: Add or remove products (one product
 * added or removed after the first run): the review, the install, done; no questions and no
 * joining (the PC keeps its place in its site).
 */
export const stepOrder = ({ manage, role }: { manage?: boolean; role: string }): StepId[] => {
  if (manage) return ["review", "install", "done"];
  const srv = isServerRole(role);
  const v: StepId[] = ["role"];
  if (srv) v.push("server");
  v.push("install");
  if (!srv) v.push("join");
  v.push("done");
  return v;
};

interface MachineLike {
  role?: string | null;
  roleChosen?: boolean;
}

/**
 * Whether the first-run setup opens by itself (`machine`: `GET /machine`; `ov`: the overview):
 * on the first run, but never on a PC an earlier Launcher set up (`roleChosen: false` with the
 * role that matches its old roles): it just sees its products.
 */
export const setupOpensItself = (machine: MachineLike | null | undefined, ov: { setup?: { firstRun?: boolean } } | null | undefined): boolean =>
  !!ov?.setup?.firstRun && !!machine && !(machine.role && !machine.roleChosen);

/**
 * Whether the setup shows its Close button: after the first run, in Add or remove products,
 * and on a PC an earlier Launcher set up (its role not chosen here), which is never made to
 * finish a setup it opened from a button. Only a first run is seen through.
 */
export const setupClosable = (machine: MachineLike | null | undefined, ov: { setup?: { firstRun?: boolean } } | null | undefined, manage?: boolean): boolean =>
  !ov?.setup?.firstRun || !!manage || !!(machine?.role && !machine.roleChosen);

/**
 * Add or remove products: the ticks to send when `key` is added (`on`) or removed, from what
 * this PC wants now (`products`: `GET /machine`'s, each with `wanted` and `default`), so the
 * products added or removed before stay as they are.
 */
export const manageOver = (products: Pick<MachineProduct, "key" | "wanted" | "default">[] | undefined, key: string, on: boolean): Record<string, boolean> => {
  const o: Record<string, boolean> = {};
  for (const p of products ?? []) if (p.wanted !== p.default) o[p.key] = p.wanted;
  o[key] = on;
  return o;
};

/** The library a server's saved site has (its choice, else its mode's default). */
export const siteLibrary = (site: SiteChoice | null | undefined): string => site?.library ?? (site?.mode === "join" ? "site" : "here");

/**
 * The setup's first question, "Which Vesper server will this PC use?": `local` (on this PC),
 * `remote` (on another computer) or `both` (this PC runs a server too, in the site found).
 */
export const CONNS = ["local", "remote", "both"] as const;

/** The answer suggested: another computer where a Vesper server was found on the network, else this PC. */
export const suggestedConn = (sitesFound: number): string => (sitesFound > 0 ? "remote" : "local");

/**
 * The role the two answers give (`operated`: someone runs services from this PC): another
 * computer's server makes an Operator station or a Display box; a server here makes Both on
 * this PC or a Server.
 */
export const roleFor = (conn: string, operated: boolean): string => (conn === "remote" ? (operated ? "operator" : "display") : operated ? "both" : "server");

/** The site a server starts with: Both joins the site found; On this PC starts a new one. */
/** Bytes as base64. */
export const base64 = (b: Uint8Array): string => {
  let s = "";
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
};

/** What the page asks about the cloud copies is filled in. */
export const cloudReady = (c: CloudForm): boolean =>
  c.by === "recovery"
    ? !!c.file && !!c.filePass
    : !!c.pass && (c.by === "drive" || (c.by === "s3" ? !!c.bucket.trim() && !!c.accessKey.trim() && !!c.secretKey : !!c.host.trim() && !!c.share.trim()));

/** `url` looks like the address Google sends the browser to after the person agreed. */
export const googleAddress = (url: string): boolean => /^https?:\/\/(127\.0\.0\.1|localhost):53682\/\S*[?&]code=/.test(url.trim());

/** A web page's link from the Launcher's own: in the tray's window the tray app opens it in the browser. */
export const outside = (href: string, inTray: boolean): string => (inTray ? "/tray/do/open-url?u=" + encodeURIComponent(href) : href);

/** The cloud copies as the Launcher takes them (`POST /restore/cloud`). */
export const cloudChoice = (c: CloudForm, recovery?: string): unknown => {
  const folder = c.folder.trim() ? { folder: c.folder.trim() } : {};
  const t = (s: string) => s.trim();
  const place =
    c.by === "recovery"
      ? { recovery, recoveryPassphrase: c.filePass, ...(c.location ? { location: c.location } : {}) }
      : c.by === "drive"
        ? { drive: true }
        : c.by === "s3"
          ? { remote: { kind: "s3", endpoint: t(c.endpoint), region: t(c.region), bucket: t(c.bucket), path: t(c.path), accessKey: t(c.accessKey), secretKey: c.secretKey } }
          : { remote: { kind: "smb", host: t(c.host), share: t(c.share), path: t(c.path), user: t(c.user), password: c.password } };
  return { place: { ...place, ...folder }, passphrase: c.pass, ...(c.sitePass ? { sitePassphrase: c.sitePass } : {}) };
};

/** When a backup was made, as a person says it. */
export const backupWhen = (at: string): string => {
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? "at an unknown time" : d.toLocaleString(undefined, { weekday: "long", month: "long", day: "numeric", hour: "numeric", minute: "2-digit" });
};

/** The collections a backup holds, in a sentence. */
export const collectionsLine = (names: string[]): string =>
  names.length === 0 ? "It holds no collection." : names.length === 1 ? `It holds the collection “${names[0]}”.` : `It holds ${names.length} collections: ${names.join(", ")}.`;

export const siteModeFor = (conn: string): string => (conn === "both" ? "join" : "new");

const DONE_LINES: Record<string, string> = {
  local: "It uses the server on this PC.",
  remote: "It uses the server on another computer.",
  both: "It runs a server and works with the site’s other servers.",
};
/** The Done screen's first words, by the first answer. */
export const doneLine = (conn: string): string => DONE_LINES[conn] ?? "";

/** The library a server gets: a new site keeps it here or not; joining uses the site's, or keeps a copy. */
export const library = (siteMode: string, codexHere: boolean): string => (siteMode === "join" ? (codexHere ? "copy" : "site") : codexHere ? "here" : "none");

/** Whether the library choice keeps Codex on this PC. */
export const codexHere = (lib: string): boolean => lib === "here" || lib === "copy";

export interface Ticked {
  oriel: boolean;
  "site-manager": boolean;
  transept: boolean;
  cantor: boolean;
  server: boolean;
  codex: boolean;
  display: boolean;
}

/**
 * The products ticked for `role` (`roles`: the API's roles with their `products`), the
 * library choice ticking Codex, then the person's ticks (`over`: key → bool). Products that
 * aren't available here (`unavailable`: keys) are never ticked.
 */
export const ticked = (
  roles: Pick<RoleOffer, "id" | "products">[] | undefined,
  role: string,
  lib: string,
  over: Record<string, boolean> | undefined,
  unavailable: string[] = [],
): { ticked: Ticked; defaults: Set<string> } => {
  const r = (roles ?? []).find((x) => x.id === role);
  const defaults = new Set(r?.products ?? []);
  if (defaults.has("server") && codexHere(lib)) defaults.add("codex");
  const on = (k: string) => !unavailable.includes(k) && (over?.[k] ?? defaults.has(k));
  const server = on("server");
  // Codex follows the library choice wherever the server is ticked (also a server added to
  // another role); the API refuses it without the server: it is the server's library.
  const codex = server && (over?.codex ?? codexHere(lib));
  return { ticked: { oriel: on("oriel"), "site-manager": on("site-manager"), transept: on("transept"), cantor: on("cantor"), server, codex, display: on("display") }, defaults };
};

/** The `products` overrides to send: only those that differ from the role's defaults. */
export const overrides = (t: Ticked, defaults: Set<string>): Record<string, boolean> => {
  const o: Record<string, boolean> = {};
  for (const [k, on] of Object.entries(t)) if (on !== defaults.has(k)) o[k] = on;
  return o;
};

/** Megabytes, rounded up, for people. */
export const mb = (bytes: number | null | undefined): string => (bytes == null ? "" : Math.max(1, Math.ceil(bytes / (1 << 20))) + " MB");

/** The digits of a typed pairing code. */
/** An off-site join token (`IDNJ1-…`, pasted or read off its QR code) rather than a server's address. */
export const isJoinToken = (s: string | null | undefined): boolean => /^\s*idnj1-/i.test(String(s ?? ""));

export const codeDigits = (code: string | null | undefined): string => String(code ?? "").replace(/\D/g, "");

/** What the pairing code field says under it. */
export const codeHelp = (code: string | null | undefined): [string, boolean] => {
  const n = codeDigits(code).length;
  if (n === 0) return ["Each code works once and lasts 10 minutes.", false];
  if (n < 6) return [`${6 - n} more digit${6 - n === 1 ? "" : "s"}`, false];
  if (n > 6) return ["A pairing code has 6 digits.", false];
  return ["Looks good.", true];
};

/** A 6-character code as people read it: `482913` → `482 913` (others as they are). */
export const spaced = (code: string | null | undefined): string => {
  const c = String(code ?? "").replace(/\s+/g, "");
  return c.length === 6 ? `${c.slice(0, 3)} ${c.slice(3)}` : c;
};

/** A code read out digit by digit (its `aria-label`). */
export const digitsLabel = (code: string): string => code.replace(/\s/g, "").split("").join(" ");

/** What is wrong with a name for this PC (as the Launcher checks it), or "". */
export const pcNameProblem = (name: string | null | undefined): string => {
  const n = String(name ?? "").trim();
  if (!n) return "Give this PC a name.";
  if ([...n].length > 60) return "At most 60 characters.";
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f-\u009f]/.test(n)) return "No line breaks or tabs.";
  return "";
};

/** When updates are installed (the setting `updates`): `[id, words]`. */
export const UPDATE_CHOICES: [string, string][] = [
  ["ask", "When I press Update"],
  ["nightly", "By itself at 2 AM"],
  ["asSoon", "By itself as soon as found"],
];

/** What a PC says when its site manages its updates (the site's "Local control of updates" off). */
export const MANAGED_WORDS = "Updates on this PC are managed by the site: an admin starts them in Vesper Site Manager ▸ Devices.";

/** Whether a person at this PC may start updates (`ov.localUpdates`; absent: yes). */
export const localUpdates = (ov: { localUpdates?: boolean } | null | undefined): boolean => ov?.localUpdates !== false;

/**
 * An app's Launch / Open button on its card and in the flyout (`inTray`: the window is the tray
 * app's, which starts the app; `busy`: the card's own work in progress; `open`: the tray app says
 * the app is open in this session, `isOpen`): whether it is shown (an installed app with a window
 * whose program is there), its words ("Open" for an app that is open: it comes to the front;
 * "Launch" otherwise), why it is disabled (`""`: it isn't), and how the last
 * Launch failed (`""`: it didn't).
 */
export const openApp = (
  ov: { programs?: Record<string, string>; opened?: Record<string, { at: string; problem?: string | null }> } | null | undefined,
  p: { product: string; name: string; state: string; waiting?: { closing?: boolean } | null },
  inTray: boolean,
  busy = false,
  open = false,
): { show: boolean; label: "Launch" | "Open"; disabled: string; problem: string } => {
  const show = inTray && !!ov?.programs?.[p.product];
  const updating = busy || p.state === "updating" || p.state === "rollingBack" || !!p.waiting?.closing;
  const why = ov?.opened?.[p.product]?.problem;
  return {
    show,
    label: open ? "Open" : "Launch",
    disabled: p.waiting?.closing
      ? `Closing ${fullName(p.name)} to update: it opens again by itself.`
      : updating
        ? `${p.name} is being updated: open it when the update is done.`
        : "",
    problem: show && why ? `${p.name} didn't open: ${why}.` : "",
  };
};

/** Which releases on GitHub (the setting `releaseChannel`): `[id, words]`. Beta is GitHub's pre-releases. */
export const RELEASE_CHOICES: [string, string][] = [
  ["stable", "Stable"],
  ["beta", "Beta (pre-releases)"],
];

/**
 * The hint under "Release channel" (`rc`: the overview's `releaseChannel` `{channel, from}`;
 * `site`: the site's name when this PC is in one, else null).
 */
export const releaseChannelHint = (rc: ReleaseChannel | null | undefined, site: string | null): string => {
  const out = ["Beta gets new features earlier and may have more bugs. Going back to Stable doesn't downgrade what's installed: you stay on your version until a newer stable one comes out."];
  if (rc?.from === "config" && rc?.channel === "beta") out.push("Beta because this Launcher was installed from a beta release.");
  if (site) out.push(`In ${site}, updates come from the site's server, which picks its releases in Vesper Site Manager › Devices. This choice counts when this PC looks on GitHub itself and for Add app.`);
  return out.join(" ");
};

/**
 * The version Add app installs from a catalogue entry (`c`: `{stable, beta}`, the beta only
 * when newer) in this PC's release channel (`channel`: "stable" or "beta"): `{version, beta}`,
 * or null when the channel has none (a product with only a beta, on Stable).
 */
export const addVersion = (c: { stable?: string | null; beta?: string | null } | null | undefined, channel: string | undefined): { version: string; beta: boolean } | null => {
  if (channel === "beta" && c?.beta) return { version: c.beta, beta: true };
  if (c?.stable) return { version: c.stable, beta: false };
  return null;
};

/**
 * Where this PC's updates come from and when that source last looked (`from`), and, with no update
 * waiting, "Up to date as of 6:00 AM" (`upToDate`, else ""). `null` when there is no source to name
 * (not in a site, and not checking GitHub itself).
 */
export const updateSource = (
  ov: Pick<Overview, "available" | "channel" | "github" | "lastCheck"> & NonNullable<OvJoin>,
  now = Date.now(),
): { from: string; upToDate: string } | null => {
  const site = siteName(ov);
  const joined = ov?.setup?.join?.state === "joined";
  let from: string;
  if (ov.github?.direct) {
    const at = ov.github.status?.lastCheck;
    from = `Checking GitHub directly (${at ? `last check ${ago(at, now)}` : "not checked yet"}).`;
  } else if (joined) {
    const gh = ov.channel?.github;
    const server = site ? `${site}'s server` : "the site's server";
    if (gh && !gh.enabled) {
      from = `Updates come from ${server}; it doesn't check GitHub now (an admin turns that on in Vesper Site Manager ▸ Devices).`;
    } else if (gh) {
      const when = gh.lastCheck ? `it last checked GitHub ${ago(gh.lastCheck, now)}` : "it hasn't checked GitHub yet";
      from = `Updates come from ${server}; ${when} (every ${gh.intervalHours} h). An admin can check now in Vesper Site Manager ▸ Devices.`;
    } else {
      const heard = ov.channel?.lastReached;
      from = `Updates come from ${server}${heard ? ` (last heard from ${ago(heard, now)})` : ""}.`;
    }
  } else {
    return null;
  }
  const at = ov.lastCheck?.at ?? ov.channel?.lastReached ?? ov.github?.status?.lastCheck;
  const none = !Object.keys(ov.available ?? {}).length;
  return { from, upToDate: none && at ? `Up to date as of ${asOf(at, now)}.` : "" };
};

/** "6:00 AM" for `iso` today, else "Dec 3, 6:00 AM". */
const asOf = (iso: string, now: number): string => {
  const d = new Date(iso);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return d.toDateString() === new Date(now).toDateString() ? time : `${d.toLocaleDateString([], { month: "short", day: "numeric" })}, ${time}`;
};

/** "checked at 6:00 AM" for a check made at `iso` (RFC 3339), or "". */
export const checkedAt = (iso: string | null | undefined): string =>
  iso ? "checked at " + new Date(iso).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "";

/**
 * What a check for updates found, in words (`check`: `CheckView` from `POST /check`; `names`:
 * product → name).
 */
export const checkWords = (check: CheckView | null | undefined, names: Record<string, string> = {}, managed = false): string => {
  if (!check) return "";
  const found = Object.entries(check.found ?? {});
  if (found.length) {
    return (
      found.map(([p, v]) => `${names[p] ?? p} ${v}`).join(", ") +
      (found.length === 1 ? " is" : " are") +
      (managed ? " ready. The site starts updates on this PC from Vesper Site Manager." : " ready. Open the Launcher to update.")
    );
  }
  if (check.problem) return "Couldn't check: " + check.problem;
  return "Everything is up to date.";
};

export interface Progress {
  text: string;
  pct: number;
  bar: "ok" | "bad" | "work" | "quiet";
  failed: boolean;
}

/**
 * A product's install or removal as the setup shows it (`ProductProgress` from
 * `GET /machine/run`): the words on its right, the bar's percent and colour (`ok`, `bad`,
 * `work`, `quiet`), and whether it failed.
 */
export const progress = (p: Pick<ProductProgress, "phase" | "percent" | "action">): Progress => {
  const pct = Math.max(0, Math.min(100, p.percent ?? 0));
  switch (p.phase) {
    case "done":
      return { text: p.action === "join" ? "Joined" : "Installed", pct: 100, bar: "ok", failed: false };
    case "removed":
      return { text: "Removed", pct: 100, bar: "quiet", failed: false };
    case "removing":
      return { text: "Removing…", pct: 50, bar: "quiet", failed: false };
    case "downloading":
      return { text: `Downloading ${pct}%`, pct, bar: "work", failed: false };
    case "installing":
      return { text: `Installing ${pct}%`, pct, bar: "work", failed: false };
    case "stopped":
      return { text: `Stopped at ${pct}%`, pct, bar: "bad", failed: false };
    case "later":
      return { text: "Not installed yet", pct: 0, bar: "quiet", failed: false };
    case "failed":
      return { text: pct > 0 ? `Stopped at ${pct}%` : "Didn't install", pct, bar: "bad", failed: true };
    case "joining":
      return { text: "Joining…", pct: 50, bar: "work", failed: false };
    case "waitingForApproval":
      return { text: "Waiting for approval", pct: 50, bar: "work", failed: false };
    default:
      return { text: "Waiting", pct: 0, bar: "work", failed: false };
  }
};

/** An app the server here goes without: its card's words, and whether it is being installed. */
export const missingCard = (
  m: MissingApp,
  run: Pick<RunView, "products"> | null | undefined,
  ui: { tried?: boolean; busy?: string },
): { state: string; busy: boolean; pct: number; note: string; failed: boolean } => {
  const p = run?.products?.find((x) => x.key === m.key);
  const under = !!p && (p.phase === "downloading" || p.phase === "installing");
  // (The Launcher fetching it by itself shows too; `waiting` alone may be another app's run.)
  const busy = m.installing || !!ui.busy || under;
  const failed = !busy && !!ui.tried;
  const g = under ? progress(p) : null;
  return {
    state: busy ? (g?.text ?? "Waiting") : "Not installed yet",
    busy,
    pct: g?.pct ?? 0,
    note: busy ? "The server keeps running while this installs." : failed ? "" : m.note,
    failed,
  };
};

export type RunPhase = "ready" | "run" | "fail" | "stopped" | "ok";

/** The run's state for the install step: `ready` (nothing under way), `run`, `fail`, `stopped`, `ok`. */
export const runPhase = (run: Pick<RunView, "state"> | null | undefined): RunPhase => {
  switch (run?.state) {
    case "applying":
      return "run";
    case "failed":
      return "fail";
    case "cancelled":
      return "stopped";
    case "done":
      return "ok";
    default:
      return "ready";
  }
};

/**
 * Pairs chosen files into packages and their signatures (`NAME` with `NAME.minisig`).
 * `files`: `{name}` objects. Returns `{pairs: [{pkg, sig}], unsigned: [names], stray: [names]}`.
 */
export const pairSignatures = <F extends { name: string }>(files: F[]): { pairs: { pkg: F; sig: F }[]; unsigned: string[]; stray: string[] } => {
  const byName = new Map(files.map((f) => [f.name, f]));
  const pairs: { pkg: F; sig: F }[] = [];
  const unsigned: string[] = [];
  const stray: string[] = [];
  for (const f of files) {
    if (f.name.endsWith(".minisig")) {
      if (!byName.has(f.name.slice(0, -".minisig".length))) stray.push(f.name);
      continue;
    }
    const sig = byName.get(f.name + ".minisig");
    if (sig) pairs.push({ pkg: f, sig });
    else unsigned.push(f.name);
  }
  return { pairs, unsigned, stray };
};

export type Tone = "ok" | "off" | "work" | "bad";

const STATES: Record<string, [string, Tone]> = {
  running: ["Running", "ok"],
  stopped: ["Stopped", "off"],
  starting: ["Starting…", "work"],
  updating: ["Updating…", "work"],
  rollingBack: ["Going back…", "work"],
  failed: ["Stopped by itself", "bad"],
  installed: ["Installed", "off"],
  needsClose: ["Waiting to update", "work"],
  unknown: ["Unknown state", "off"],
};
/** A product's state for its card and the flyout: words and colour (`ok`, `off`, `work`, `bad`). */
export const productState = (p: { state: string }): [string, Tone] => STATES[p.state] ?? [String(p.state ?? ""), "off"];

/**
 * An app's state with whether it is open in this session (`open`, from the tray app: `isOpen`):
 * an installed app that is open reads "Open", in the colour of running things; updating,
 * waiting to update and the rest keep their own words.
 */
export const appState = (p: { state: string }, open: boolean): [string, Tone] => (open && p.state === "installed" ? ["Open", "ok"] : productState(p));

/**
 * Whether the tray app says `product` is open in this session (`openApps`: the apps it last
 * listed, `window.vesperOpenApps`; `null`: none listed, as in a browser).
 */
export const isOpen = (openApps: readonly string[] | null | undefined, product: string): boolean => !!openApps?.includes(product);

type OvKinds = { kinds?: Record<string, string>; hasLog?: Record<string, boolean> } | null | undefined;

/** Products with a Launch and Stop (not the Launcher itself, nor a package of programs). */
export const isApp = (ov: OvKinds, product: string): boolean => !["self", "package"].includes(ov?.kinds?.[product] ?? "dir");

/** Installed but not run by the Launcher (Oriel: an app people open themselves; a package of programs). */
export const installedOnly = (ov: OvKinds, product: string): boolean => ov?.kinds?.[product] === "package";

/** Whether the Launcher has a log to show for a product (not for an app it doesn't run). */
export const hasLog = (ov: OvKinds, product: string): boolean => ov?.hasLog?.[product] ?? !installedOnly(ov, product);

/** A product's name as the update prompts say it ("Vesper Oriel"). */
export const fullName = (name: string): string => (name.startsWith("Vesper") ? name : `Vesper ${name}`);

/** A waiting update in words: "Vesper Oriel is open on FRONT-PC. Close it to update." (closing: "Closing Vesper Oriel to update…"). */
export const waitingLine = (p: Pick<LauncherProduct, "name" | "waiting">, pc: string): string => {
  if (!p.waiting) return "";
  if (p.waiting.closing) return `Closing ${fullName(p.name)} to update…`;
  return `${fullName(p.name)} is open on ${pc}. Close it to update.`;
};

export interface WaitingAsk {
  product: string;
  title: string;
  text: string;
}

/**
 * The question the window asks for an app whose update waits until it is closed (the tray app
 * brings the window to the front): the first one not put off ("Later"), not closing already and
 * not asked by the app itself (Oriel asks in its own window). `null`: nothing to ask.
 */
export const waitingAsk = (ov: { status?: { products?: Pick<LauncherProduct, "product" | "name" | "waiting">[] } } | null | undefined): WaitingAsk | null => {
  const p = (ov?.status?.products ?? []).find((x) => x.waiting && !x.waiting.later && !x.waiting.closing && !x.waiting.asking);
  if (!p?.waiting) return null;
  const name = fullName(p.name);
  return {
    product: p.product,
    title: `${name} is open. Close it and update now?`,
    text: `Version ${p.waiting.to} is ready. ${name} closes, updates and opens again by itself.`,
  };
};

export interface CardView {
  crashed: boolean;
  start: boolean;
  stop: boolean;
  logs: boolean;
  note: string;
}

type CardOv = { kinds?: Record<string, string>; hasLog?: Record<string, boolean>; available?: Record<string, string>; status?: { platform?: string; machineName?: string }; localUpdates?: boolean } | null | undefined;

/**
 * What a product's card shows besides its state: whether it shows the "stopped by itself"
 * panel (`crashed`), Start, Stop and Logs, and its note. An app the Launcher installs but
 * doesn't run (Oriel) shows `Installed` and how to open it (nothing when it has an Open button,
 * `openable`): no Start or Stop, no crash panel, no restarts, and no Logs when it has none.
 */
export const card = (ov: CardOv, p: Pick<LauncherProduct, "product" | "state" | "version" | "previous" | "lastUpdate" | "name" | "waiting">, openable = false): CardView => {
  const avail = ov?.available?.[p.product];
  const runnable = isApp(ov, p.product);
  const running = p.state === "running";
  const crashed = runnable && p.state === "failed";
  const where = osName(ov?.status?.platform) === "Windows" ? "the Start menu" : "the app menu";
  let note: string;
  if (crashed) note = "Not running";
  else if (p.waiting) note = waitingLine(p, ov?.status?.machineName ?? "this PC");
  else if (avail) note = localUpdates(ov) ? `Version ${avail} is ready.` : `Version ${avail} is ready; the site starts the update.`;
  else if (p.lastUpdate?.result === "installed" && p.previous) note = `Updated from ${p.previous}`;
  else if (installedOnly(ov, p.product))
    note =
      p.state === "installed" ? (openable ? "" : `Open it from ${where}`) : p.state === "updating" || p.state === "rollingBack" ? "" : p.version ? "Not installed" : "Not installed yet";
  else note = running ? "Running" : p.version ? "Not running" : "Not installed yet";
  return { crashed, start: runnable && !crashed && !running, stop: runnable && running, logs: hasLog(ov, p.product), note };
};

/**
 * The sites found on the network as the setup lists them: by the site's name, else (an older
 * server, or one in another server's site) by its host name. The server on this PC (`here`)
 * is left out: it is no site to join, nor a sign that this PC is one of several.
 */
export const sitesFound = (list: FoundSite[] | null | undefined): FoundSite[] =>
  (list ?? []).filter((s) => !s.here).map((s) => ({ ...s, name: s.site || s.host || s.name }));

type OvJoin = { setup?: { join?: { state: string; serverName?: string | null; server?: string } } } | null | undefined;

/** The site's name, as the screens show it. */
export const siteName = (ov: OvJoin): string => {
  const j = ov?.setup?.join;
  return j && j.state !== "notJoined" ? j.serverName || j.server || "" : "";
};

/** This PC's Leaving card: offered while it is in a site, but not where it can't work. */
export type LeaveCard = { kind: "leave" | "here"; title: string; text: string } | null;

/**
 * This PC's Leaving card (This PC tab): none outside a site; `leave` (the "Leave the site…"
 * button) in one; `here` on the PC whose own Vesper server runs the site (`ov.siteHere`): the
 * Launcher refuses to leave there (the site keeps running and the PC would join again by
 * itself), so the card says why and how to stop running the site here instead.
 */
export const leaveCard = (ov: (OvJoin & { siteHere?: ErrorSite | null }) | null | undefined): LeaveCard => {
  if (ov?.setup?.join?.state !== "joined") return null;
  if (ov.siteHere) {
    return {
      kind: "here",
      title: `${ov.siteHere.siteName} runs on this PC`,
      text:
        "This PC's Vesper server runs the site, so this PC can't leave it: it would join again by itself. " +
        "To stop running the site here, remove the Vesper server from this PC (Add or remove products, on the Products tab), " +
        "or make it part of another server's site with “Join that site” in Vesper Site Manager ▸ Security.",
    };
  }
  return { kind: "leave", title: `Leave ${siteName(ov)}`, text: "This PC stops being part of the site. Vesper stays installed." };
};

/** The PC's link to its site as the Site card says it: `again` (paired before the link
 *  existed: nothing reaches the server until the PC pairs again), `waiting` (the link isn't up
 *  yet or is down: the apps wait for it), `ok`; null outside a site. */
export type LinkLine = { kind: "ok" | "waiting" | "again"; text: string } | null;

export const linkLine = (ov: (OvJoin & { link?: LauncherLink | null }) | null | undefined): LinkLine => {
  if (ov?.setup?.join?.state !== "joined" || !ov.link) return null;
  const l = ov.link;
  const site = l.site || siteName(ov) || "the site";
  if (l.pairAgain) {
    return {
      kind: "again",
      text: `Pair this PC again to connect: it was paired with ${site} before the site's link existed, so its apps can't reach the server. Leave the site below, then join it again.`,
    };
  }
  if (l.proxy && l.connected) {
    const how = l.transport === "quic" ? "QUIC" : l.transport === "websocket" ? "WebSocket" : "";
    return { kind: "ok", text: `Connected to ${site}${how ? ` (${how})` : ""}. Oriel, Site Manager, Transept and Cantor | Live reach the server through this connection.` };
  }
  return { kind: "waiting", text: `Connecting to ${site}…${l.error ? ` ${l.error}` : ""} The apps wait for this connection.` };
};

/** A refused window action in plain words: a `409 siteRunHere` as Oriel says it, else the Launcher's message. */
export const errorWords = (e: unknown): string => {
  if (e instanceof LauncherError && e.code === "siteRunHere") return siteRunHereText((e.data as { site?: ErrorSite } | null)?.site, e.message);
  return e instanceof Error ? e.message : String(e);
};

/** The Vesper server's port (the site's servers and the one on this PC). */
export const SERVER_PORT = 5555;

/** `http://192.0.2.10:5555` (or `192.0.2.10`, `host:port`) → `192.0.2.10:5555`; null when it isn't an address. */
export const hostPort = (s: string | null | undefined): string | null => {
  const t = String(s ?? "").trim();
  if (!t) return null;
  try {
    const u = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(t) ? t : "http://" + t);
    return u.hostname ? `${u.hostname}:${u.port || SERVER_PORT}` : null;
  } catch {
    return null;
  }
};

export interface SiteSettingsLink {
  server: string;
  here: boolean;
  /** Vesper Site Manager is installed here and opens it (else the browser). */
  app: boolean;
  href: string;
  open: string;
  where: string;
}

type SiteOv =
  | {
      status?: { products?: { product: string; version?: string }[] };
      setup?: { join?: { state: string; server?: string } };
      channel?: { server?: string | null };
    }
  | null
  | undefined;

/**
 * "Site settings": where the site is managed from this PC (`ov`: the overview; `inTray`: the
 * page is in the tray app's window or flyout). The server: the one on this PC when it has the
 * Vesper server, else the site's server this PC is joined to; none (null) without a site. It
 * opens in Vesper Site Manager when that is installed here (`vesper-site-manager://open?server=…`),
 * else in the browser (the same app from the server, `http://<server>/admin/`). In the tray, the page can't
 * open either itself: `open` asks the tray app (`/tray/do/open-url?u=…`), which opens it on
 * the desktop (only these addresses: it checks).
 */
export const siteSettings = (ov: SiteOv, inTray = false): SiteSettingsLink | null => {
  const products = ov?.status?.products ?? [];
  const has = (id: string) => products.some((p) => p.product === id && p.version);
  const here = has("vesper");
  const j = ov?.setup?.join;
  // (Joined only: a channel left behind after leaving the site doesn't count.)
  const server = here ? `127.0.0.1:${SERVER_PORT}` : j?.state === "joined" ? hostPort(ov?.channel?.server || j.server) : null;
  if (!server) return null;
  const app = has("vesper-site-manager");
  const href = app ? `vesper-site-manager://open?server=${encodeURIComponent(server)}` : `http://${server}/admin/`;
  return { server, here, app, href, open: inTray ? "/tray/do/open-url?u=" + encodeURIComponent(href) : href, where: app ? "Opens in Site Manager" : "Opens in the browser" };
};

export interface StatusView {
  level: "ok" | "work" | "bad" | "dead";
  text: string;
  alert?: { title: string; text: string };
  pct?: number | null;
}

/**
 * How this PC stands, for the window's pill, the flyout's status line and its alert:
 * `level` `ok`, `work`, `bad` or `dead` (no answer), words, and an alert `{title, text}`.
 */
export const status = (ov: Overview | null | undefined): StatusView => {
  if (!ov) {
    return {
      level: "dead",
      text: "The Launcher isn't answering",
      alert: {
        title: "Your apps are still running",
        text: "Only the Launcher isn't answering. Oriel and anything else keep working. Restarting this PC starts it again.",
      },
    };
  }
  const site = siteName(ov);
  const j = ov.setup.join;
  const products = ov.status.products ?? [];
  const crashed = products.find((p) => p.state === "failed");
  const run = ov.run?.state;
  if (crashed) {
    return {
      level: "bad",
      text: `${crashed.name} stopped by itself`,
      alert: {
        title: `${crashed.name} stopped by itself`,
        text: crashed.restarts
          ? `It was restarted ${crashed.restarts} time${crashed.restarts === 1 ? "" : "s"} and stopped each time. Open the Launcher to see what happened.`
          : "Open the Launcher to start it again or see what happened.",
      },
    };
  }
  if (run === "failed") {
    return { level: "bad", text: "Setting up this PC didn't finish", alert: { title: "Setting up this PC didn't finish", text: "It tries again by itself every minute. Open the Launcher to see why." } };
  }
  if (ov.channel?.problem && j.state === "joined") {
    return { level: "bad", text: `Can't reach ${site}'s server`, alert: { title: "Can't reach the server", text: "Check the server PC is on, or open the Launcher for help." } };
  }
  if (j.state === "notJoined" && j.problem) {
    return { level: "bad", text: "Not in a site", alert: { title: "This PC isn't in a site", text: j.problem + " Open the Launcher to ask to join again." } };
  }
  const busy = products.find((p) => ["updating", "rollingBack", "starting"].includes(p.state));
  if (run === "applying") {
    const p = (ov.run?.products ?? []).find((x) => !["done", "removed", "waiting"].includes(x.phase));
    return { level: "work", text: p ? `${progress(p).text.replace(/ \d+%$/, "")} ${p.name}… ${p.percent ?? 0}%` : "Setting up this PC…", pct: p?.percent ?? null };
  }
  if (busy) return { level: "work", text: `${productState(busy)[0].replace("…", "")} ${busy.name}…` };
  const waits = products.find((p) => p.waiting && !p.waiting.later);
  if (waits) return { level: "work", text: `${fullName(waits.name)} is open: close it to update` };
  if (j.state === "waiting") return { level: "work", text: "Waiting for approval to join " + site };
  const updates = Object.keys(ov.available ?? {}).length;
  const joined = j.state === "joined" ? " · joined " + site : "";
  if (updates) return { level: "ok", text: `${updates} update${updates === 1 ? "" : "s"} ready${joined}` };
  return { level: "ok", text: (products.some((p) => p.state === "running") ? "Everything is running" : "All good") + joined };
};

/** The health bars: `[name, percent]` (CPU, Memory, Disk), those known. */
export const health = (h: Partial<MachineHealth> | null | undefined): [string, number][] => {
  const v: [string, number][] = [];
  if (h?.cpuPercent != null) v.push(["CPU", Math.round(h.cpuPercent)]);
  if (h?.memoryTotal && h.memoryAvailable != null) v.push(["Memory", Math.round(100 - (100 * h.memoryAvailable) / h.memoryTotal)]);
  if (h?.diskTotal && h.diskFree != null) v.push(["Disk", Math.round(100 - (100 * h.diskFree) / h.diskTotal)]);
  return v;
};

/** `linux-x86_64` → `Linux`. */
export const osName = (platform: string | null | undefined): "Windows" | "Linux" => (String(platform ?? "").startsWith("windows") ? "Windows" : "Linux");

/** How a product on the done screen is opened. */
export const howToOpen = (key: string, { linux, role, site, library }: { linux: boolean; role: string; site: string; library: string }): string => {
  switch (key) {
    case "oriel":
      return `In the ${linux ? "app menu" : "Start menu"} under Vesper, or from the tray icon. It connects to ${role === "both" ? "the server on this PC" : (site || "your church") + "'s server"} by itself.`;
    case "site-manager":
      return `In the ${linux ? "app menu" : "Start menu"} under Vesper. It looks after ${site || "the site"}: its PCs, screens' machines, backups and updates.`;
    case "transept":
      return `In the ${linux ? "app menu" : "Start menu"} under Vesper. It connects to ${role === "both" ? "the server on this PC" : (site || "your church") + "'s server"} and runs its switcher there.`;
    case "cantor":
      return `In the ${linux ? "app menu" : "Start menu"} under Vesper. It connects to ${role === "both" ? "the server on this PC" : (site || "your church") + "'s server"} and mixes on its sound desk there.`;
    case "server":
      return "Runs by itself whenever this PC is on. There is nothing to open.";
    case "codex":
      return library === "copy" ? "Keeps a backup copy of the library, updated by itself." : "Holds the site's library. Runs by itself; manage it in Vesper Site Manager.";
    default:
      return linux
        ? "Starts full-screen by itself when this box switches on."
        : "Starts full-screen by itself when the box's display account signs in: set this PC to sign in automatically.";
  }
};

export interface IdnSites {
  program: string;
  active: string | null;
  others: { name: string; how: string; bad: boolean }[];
  notice: { text: string; bad: boolean } | null;
}

/**
 * The sites this PC's IDN Node remembers, as This PC shows them (`machine.idnSites`; read-only):
 * the active one, the others with how they stand, and the latest switch or revocation.
 * `null` when there are none.
 */
export const idnSites = (view: IdnSitesView | null | undefined): IdnSites | null => {
  const sites = view?.sites ?? [];
  if (!view || !sites.length) return null;
  const name = (s: (typeof sites)[number]) => (s.name || "").trim() || s.id || s.server || "A site";
  const active = sites.find((s) => s.active);
  const others = sites
    .filter((s) => !s.active)
    .map((s) => ({
      name: name(s),
      how: s.revoked ? "Removed this PC" : !s.joined ? "Waiting to join" : s.found ? "Found on this network" : "Not on this network now",
      bad: !!s.revoked,
    }));
  const n = view.notice;
  let notice: IdnSites["notice"] = null;
  if (n) {
    const site = n.site || "another site";
    if (n.kind === "switched") notice = { text: n.auto ? `Switched to ${site} by itself${n.from ? ` (${n.from} was out of reach)` : ""}` : `Switched to ${site}`, bad: !!n.auto };
    else if (n.kind === "revoked") notice = { text: `${site} removed this PC`, bad: true };
    else if (n.kind === "tooMany") notice = { text: `Too many sites remembered${n.max ? ` (at most ${n.max})` : ""}`, bad: true };
  }
  return { program: view.program, active: active ? name(active) : null, others, notice };
};

/** Whether this PC runs the Vesper server (the admin password's reset is offered then). */
export const serverHere = (ov: { status?: { products?: { product: string; version?: string }[] } } | null | undefined, machine?: { products?: Pick<MachineProduct, "key" | "installed">[] } | null): boolean =>
  !!ov?.status?.products?.some((p) => p.product === "vesper" && p.version) || !!machine?.products?.some((p) => p.key === "server" && p.installed);

export { ADMIN_PASSWORD_MIN };

/** The admin password's reset, before it is sent: what is wrong with the two typed, or "". */
export const resetProblem = (password: string, again: string): string => {
  if ([...password].length < ADMIN_PASSWORD_MIN) return `At least ${ADMIN_PASSWORD_MIN} characters.`;
  if (password !== again) return "The two passwords aren't the same.";
  return "";
};
