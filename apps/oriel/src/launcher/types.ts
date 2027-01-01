// What the Launcher's local API answers (crates/vesper-launcher/src/api.rs), as the window and
// the tray's flyout read it. Only the fields the screens use.

import type { CameraPicture, ChannelGithub, ErrorSite, LauncherLink, LauncherProduct, MachineHealth } from "$protocol";

export type JoinState = "notJoined" | "waiting" | "joined";

/** `setup.join`: how this PC stands with its site. */
export interface JoinView {
  state: JoinState;
  server?: string;
  serverName?: string | null;
  /** Joined: the site's name (the server's while it isn't known). */
  siteName?: string | null;
  expiresInSeconds?: number;
  checkCode?: string | null;
  problem?: string | null;
  /** Joining off site with an off-site join token: asking to join (`asking`), or admitted and fetching its keys over the site's link. */
  offSite?: boolean;
  /** Off site, asking to join: not on the site at all until someone there approves it. */
  asking?: boolean;
  /** About this request, for people (a wrong code: waits for approval instead; trying again). */
  note?: string | null;
}

/** One product's install or removal (`GET /machine/run`). */
export interface ProductProgress {
  key: string;
  name: string;
  action: string;
  phase: string;
  percent?: number;
  received?: number;
  total?: number;
  attempt?: number;
  message?: string;
  details?: string;
}

export interface RunStep {
  state: string;
  message?: string;
  details?: string;
}

/** An app the server on this PC goes without for now (`run.missing`). */
export interface MissingApp {
  key: string;
  product: string;
  name: string;
  what: string;
  /** Why it isn't here and what happens next. */
  note: string;
  /** "Install now" was chosen, and it is under way. */
  installing: boolean;
}

/** The run under way (installs and removals the setup asked for). */
export interface RunView {
  state: string;
  products?: ProductProgress[];
  steps?: RunStep[];
  notes?: string[];
  /** The apps the server here goes without for now. */
  missing?: MissingApp[];
  at?: string | null;
  /** A restore from Google Drive waits for the person to sign in there. */
  google?: { url: string; busy: boolean; problem?: string } | null;
}

export interface Settings {
  autoRestart: boolean;
  updates: string;
  trayAtLogin: boolean;
  releaseChannel?: string;
}

/** `POST /check`'s answer. */
export interface CheckView {
  at?: string;
  source?: string;
  problem?: string | null;
  found?: Record<string, string>;
}

export interface ReleaseChannel {
  channel: string;
  from: string;
}

/** `GET /overview`. */
export interface Overview {
  status: {
    machineId?: string;
    machineName: string;
    launcherVersion: string;
    platform: string;
    roles?: string[];
    products: LauncherProduct[];
    health: MachineHealth;
  };
  available: Record<string, string>;
  /** How each product is installed (`self`, `package`, `deb`, `nsis`, `dir`). */
  kinds?: Record<string, string>;
  hasLog?: Record<string, boolean>;
  channel: {
    server?: string | null;
    lastReport?: string | null;
    problem?: string | null;
    /** When a report last reached the site's server (else the join). */
    lastReached?: string | null;
    /** How the site's server checks GitHub, as its last report answer said. */
    github?: ChannelGithub | null;
  };
  setup: {
    firstRun: boolean;
    join: JoinView;
    machineName: string;
    defaultMachineName: string;
    machineId: string;
  };
  /** The site this PC is in, when the Vesper server on this PC runs it (no Leave then). */
  siteHere?: ErrorSite | null;
  /** The PC's link to its site (the apps reach its server through it). */
  link?: LauncherLink | null;
  /** The Launcher's own GitHub checks: `direct` while it checks GitHub itself (no church server). */
  github?: { direct?: boolean; status?: { lastSuccess?: string | null; lastCheck?: string | null } };
  run?: RunView;
  settings?: Settings;
  lastCheck?: CheckView | null;
  releaseChannel?: ReleaseChannel;
  /** A person at this PC may start updates (`false`: the site manages them, from Vesper Site Manager). Absent: yes. */
  localUpdates?: boolean;
  /** The program of each installed app with a window (Oriel, Transept, Cantor | Live): the tray app opens it. */
  programs?: Record<string, string>;
  /** How the last Open of each app went, as the tray app said. */
  opened?: Record<string, { at: string; problem?: string | null }>;
}

/** A role the setup offers (`GET /machine`'s `roles`). */
export interface RoleOffer {
  id: string;
  name: string;
  description?: string;
  available: boolean;
  note?: string;
  products: string[];
}

/** A product as the setup lists it (`GET /machine`'s `products`). */
export interface MachineProduct {
  key: string;
  product?: string;
  name: string;
  what: string;
  wanted: boolean;
  default: boolean;
  installed: boolean;
  version?: string;
  available: boolean;
  note?: string;
}

export interface SiteChoice {
  mode?: string;
  name?: string;
  server?: string;
  library?: string;
}

export interface IdnSiteRow {
  id?: string;
  name?: string;
  server?: string;
  active?: boolean;
  found?: boolean;
  joined?: boolean;
  revoked?: boolean;
}

export interface IdnSitesView {
  program: string;
  sites: IdnSiteRow[];
  notice?: { kind: string; site?: string; from?: string; auto?: boolean; max?: number } | null;
}

/** `GET /machine`. */
export interface MachineView {
  platform: string;
  role: string | null;
  roleChosen: boolean;
  roles: RoleOffer[];
  products: MachineProduct[];
  site?: SiteChoice | null;
  source?: string;
  idnSites?: IdnSitesView;
  /** The site's pages on the Vesper server here, for any web browser (absent: no server here). */
  adminUrl?: string;
}

/** A site found on the network (`GET /sites`). */
export interface FoundSite {
  name: string;
  site?: string | null;
  url: string;
  host: string;
  version?: string;
  here?: boolean;
}

/** `POST /machine/review`. */
export interface ReviewRow {
  key: string;
  name: string;
  detail: string;
  sizeBytes?: number;
}
export interface Review {
  kept: ReviewRow[];
  installed: ReviewRow[];
  removed: ReviewRow[];
  warnings?: string[];
  needsConfirm?: boolean;
  downloadBytes?: number;
  nothing?: boolean;
}

/** `GET /diagnostics`. */
export interface DoctorCheck {
  title: string;
  subject?: string;
  status: string;
  explanation: string;
  fix?: string;
}
export interface DoctorGroup {
  title: string;
  status: string;
  about: string;
  checks: DoctorCheck[];
}
export interface Diagnostics {
  launcher: [string, string, boolean?][];
  report: string;
  doctor: { headline: string; problems: number; warnings: number; problem?: string | null; groups: DoctorGroup[] };
}

/** The cloud copies a new server is set up from (`POST /launcher/v1/restore/cloud`): the storage
 *  locations in the recovery file (none: a place typed in). */
export interface RestoreCloud {
  locations: string[];
}
/** A lost server's backup, checked by the Launcher (`POST /launcher/v1/restore`). */
export interface RestoreFile {
  file: string;
  serverName: string;
  serverId: string;
  createdAt: string;
  collections: string[];
}

/** Where the cloud copies are, as typed: a recovery file, the storage's own sign-in, or Google
 *  Drive (signed in to during the install, once the server runs). */
export interface CloudForm {
  by: "recovery" | "drive" | "s3" | "smb";
  file: File | null;
  filePass: string;
  /** The nightly backups' passphrase ("": the recovery file's). */
  pass: string;
  /** The site's own backups' passphrase ("": one of the others). */
  sitePass: string;
  /** Which of the recovery file's locations. */
  location: string;
  /** The copies' folder ("": as the cloud backup sets it). */
  folder: string;
  endpoint: string;
  region: string;
  bucket: string;
  accessKey: string;
  secretKey: string;
  host: string;
  share: string;
  user: string;
  password: string;
  path: string;
}

/** `GET /camera`: Vesper Camera, the webcam that shows one of the site's pictures. */
export interface CameraView {
  /** The name video-call programs list it by. */
  name: string;
  /** Why this PC can't have one. */
  unsupported?: string;
  on: boolean;
  /** What it shows. */
  picture: CameraPicture | null;
  /** What can be chosen: what the site's server sends now. */
  pictures: CameraPicture[];
  /** Why there is nothing to choose. */
  empty?: string;
  state: "off" | "settingUp" | "starting" | "ready" | "problem";
  /** Why it doesn't show the picture, and what to do. */
  problem?: string;
  /** What the program or the system said, for support. */
  detail?: string;
  /** Trying again can help. */
  retry: boolean;
}
