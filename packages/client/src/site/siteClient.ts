// Typed REST client for the site (crates/protocol/README.md, "Site" and "Site access and
// pairing"): status and settings, the admin password, the session (unlock, sign in), the PCs,
// pairing codes, devices, join requests and codes, the approval window, PCs waiting for
// approval, the site's phones, its API keys, users, audit, events, remote access, cloud backup and this
// server's membership of another site. Plain TypeScript over a RestClient; errors stay `ApiRequestError`s.

import type {
  AcknowledgeAlert,
  AcknowledgedAlert,
  AddPhone,
  OffSiteJoin,
  OffSiteJoinMade,
  OffSiteJoinMake,
  SiteLinkNeed,
  SiteLinkNeedPut,
  AccessSetup,
  CloudLibrary,
  CloudLibraryPut,
  CloudBackup,
  SiteBackupsPut,
  SiteStorage,
  StorageAdd,
  StorageChange,
  StorageChanged,
  StorageDriveFinish,
  StorageDriveStart,
  StorageDriveUrl,
  StorageHoldSet,
  StorageRecoveryFile,
  CloudBackupPut,
  CloudVerifyStart,
  FinishSetup,
  ApprovePairing,
  MintPairingCode,
  PatchPhone,
  PcRole,
  Phone,
  PhoneKind,
  PhonePairing,
  PutPc,
  SetAdminPassword,
  SitePairingCode,
  SitePc,
  ApproveJoin,
  DenyPairing,
  IdentifyDevice,
  JoinCodeInfo,
  JoinRequestInfo,
  JoinSite,
  LogSnapshot,
  PairingRequest,
  PutSiteUser,
  RemoteAccess,
  RemoteAccessSettings,
  RestartDevice,
  RestartService,
  MachineFaults,
  ServerServices,
  ServiceId,
  SetService,
  SetDeviceRelay,
  SiteApiKey,
  SiteAuditEntry,
  SiteDevice,
  SiteEvent,
  SiteMembership,
  SiteName,
  SiteSession,
  SiteSettings,
  SiteSignIn,
  SiteStatus,
  SiteUser,
  UndoAcknowledge,
} from "$protocol";
import type { RestClient } from "../rest";
import { SERVICE_CHANGE_MS } from "../services";

const enc = encodeURIComponent;
const servicesPath = (fp: string | null) => (fp ? `/site/devices/${enc(fp)}/services` : "/server/services");

export class SiteClient {
  constructor(readonly rest: RestClient) {}

  status = () => this.rest.get<SiteStatus>("/site");
  settings = () => this.rest.get<SiteSettings>("/site/settings");
  /** Names the site (admins): what other PCs' Launchers list it by. */
  setName = (name: string) => this.rest.request<SiteName>("PUT", "/site/name", { name: name.trim() } satisfies SiteName);
  /** Changes the join mode or the access setup (admins; `If-Match` with the settings'
   *  revision). The server takes whole settings (`enabled`, `joinMode`, `access`), so the fields
   *  not being changed are read first. */
  saveSettings = async (changes: { joinMode?: SiteSettings["joinMode"]; access?: AccessSetup }, revision: string | null) => {
    const cur = await this.settings();
    // (`adminPasswordSet` and `revision` are answers only: not sent.)
    const body = { enabled: cur.enabled, joinMode: changes.joinMode ?? cur.joinMode, access: changes.access ?? cur.access };
    return this.rest.request<SiteSettings>("PUT", "/site/settings", body, undefined, { ifMatch: revision });
  };
  /** Sets or changes the site's admin password (`current` when one is set). */
  setAdminPassword = (body: SetAdminPassword) => this.rest.request<void>("PUT", "/site/admin-password", body);

  session = () => this.rest.get<SiteSession>("/site/session");
  signIn = (body: SiteSignIn) => this.rest.request<SiteSession>("POST", "/site/session", body);
  signOut = () => this.rest.request<void>("DELETE", "/site/session");
  unlock = (password: string) => this.rest.request<SiteSession>("POST", "/site/unlock", { password });
  lock = () => this.rest.request<void>("DELETE", "/site/unlock");

  devices = () => this.rest.get<SiteDevice[]>("/site/devices");
  removeDevice = (fp: string) => this.rest.request<void>("DELETE", `/site/devices/${enc(fp)}`);
  allowDevice = (fp: string) => this.rest.request<void>("POST", `/site/devices/${enc(fp)}/allow`);
  /** A link test of a machine on the site's link (operators): answered at once, `link.test` running. */
  linkTest = (fp: string) => this.rest.request<SiteDevice>("POST", `/site/devices/${enc(fp)}/link-test`);
  linkNeed = () => this.rest.get<SiteLinkNeed>("/site/link-need");
  /** Off-site join tokens (admins): listed without the token; made (the token this once); taken back. */
  offSiteJoins = () => this.rest.get<OffSiteJoin[]>("/site/off-site-joins");
  makeOffSiteJoin = (body: OffSiteJoinMake) => this.rest.request<OffSiteJoinMade>("POST", "/site/off-site-joins", body);
  revokeOffSiteJoin = (id: string) => this.rest.request<void>("DELETE", `/site/off-site-joins/${enc(id)}`);
  setLinkNeed = (body: SiteLinkNeedPut) => this.rest.request<SiteLinkNeed>("PUT", "/site/link-need", body);
  identify = (fp: string, body: IdentifyDevice = {}) => this.rest.request<void>("POST", `/site/devices/${enc(fp)}/identify`, body);
  restart = (fp: string, body: RestartDevice) => this.rest.request<void>("POST", `/site/devices/${enc(fp)}/restart`, body);
  /** What is wrong on a Vesper server's machine now (null: on the server asked). */
  faults = (fp: string | null) => this.rest.get<MachineFaults>(fp ? `/site/devices/${enc(fp)}/faults` : "/server/faults");
  /** The alerts somebody acknowledged, the newest first. */
  acknowledged = () => this.rest.get<AcknowledgedAlert[]>("/site/alerts/acknowledged");
  /** Acknowledges one, or takes that back (admins): the list after it. */
  acknowledge = (body: AcknowledgeAlert) => this.rest.request<AcknowledgedAlert[]>("POST", "/site/alerts/acknowledged", body);
  undoAcknowledge = (key: string) => this.rest.request<AcknowledgedAlert[]>("POST", "/site/alerts/acknowledged/undo", { key } satisfies UndoAcknowledge);
  /** The services of a Vesper server of the site (null: of the server asked, one without an IDN
   *  Node). Out of reach: what it last said, `reachable: false`. */
  services = (fp: string | null) => this.rest.get<ServerServices>(servicesPath(fp));
  /** Turns one on or off (admins; `409 liveShow` while it is in use, without `confirm`). */
  setService = (fp: string | null, id: ServiceId, body: SetService) =>
    this.rest.request<ServerServices>("PUT", `${servicesPath(fp)}/${id}`, body, undefined, { timeoutMs: SERVICE_CHANGE_MS });
  /** Restarts one (admins; the same `409 liveShow`). */
  restartService = (fp: string | null, id: ServiceId, body: RestartService) =>
    this.rest.request<ServerServices>("POST", `${servicesPath(fp)}/${id}/restart`, body, undefined, { timeoutMs: SERVICE_CHANGE_MS });
  /** Marks the machine a pairing relay, or not (admins). */
  setRelay = (fp: string, body: SetDeviceRelay) => this.rest.request<void>("POST", `/site/devices/${enc(fp)}/relay`, body);
  /** Asks the machine for a new log snapshot. */
  takeLogs = (fp: string) => this.rest.request<void>("POST", `/site/devices/${enc(fp)}/logs`);
  logs = (fp: string) => this.rest.get<LogSnapshot[]>(`/site/devices/${enc(fp)}/logs`);
  /** A log file as text. */
  async logFile(fp: string, snapshot: string, file: string, auth: { token: () => string | null }): Promise<string> {
    const headers: Record<string, string> = { Accept: "text/plain" };
    const t = auth.token();
    if (t) headers.Authorization = `Bearer ${t}`;
    Object.assign(headers, this.rest.sessionHeader());
    const res = await fetch(this.rest.url(`/site/devices/${enc(fp)}/logs/${enc(snapshot)}/${enc(file)}`), { headers });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return res.text();
  }

  joinRequests = () => this.rest.get<JoinRequestInfo[]>("/site/join-requests");
  approveJoin = (id: number, body: ApproveJoin = {}) => this.rest.request<void>("POST", `/site/join-requests/${id}/approve`, body);
  denyJoin = (id: number) => this.rest.request<void>("POST", `/site/join-requests/${id}/deny`);

  /** Opens the approval window (`seconds`, 600 by default on the server). */
  openWindow = (seconds?: number) => this.rest.request<void>("POST", "/site/pairing", seconds ? { seconds } : {});
  closeWindow = () => this.rest.request<void>("DELETE", "/site/pairing");

  /** The site code (`404` while there is none). */
  joinCode = () => this.rest.get<JoinCodeInfo>("/site/join-code");
  newJoinCode = () => this.rest.request<JoinCodeInfo>("POST", "/site/join-code");

  pairings = () => this.rest.get<PairingRequest[]>("/site/pairings");
  /** Approves a waiting pairing with the PC's role (absent: the server's default). */
  approvePairing = (id: string, role?: PcRole) => this.rest.request<void>("POST", `/site/pairings/${enc(id)}/approve`, (role ? { role } : {}) satisfies ApprovePairing);

  /** The site's PCs (one row each, with their app keys and role). */
  pcs = () => this.rest.get<SitePc[]>("/site/pcs");
  /** Renames a PC or changes its role (admins). */
  putPc = (id: string, body: PutPc) => this.rest.request<SitePc>("PUT", `/site/pcs/${enc(id)}`, body);
  /** Removes a PC: every key of it is revoked (admins). */
  removePc = (id: string) => this.rest.request<void>("DELETE", `/site/pcs/${enc(id)}`);

  /** The site's phones, archived ones too, with what the sound desk gives each. */
  phones = () => this.rest.get<Phone[]>("/phones");
  /** A new phone (operators): its pairing code and QR code. */
  addPhone = (name?: string, kind: PhoneKind = "phone") =>
    this.rest.request<PhonePairing>("POST", "/phones", { ...(name?.trim() ? { name: name.trim() } : {}), ...(kind === "phone" ? {} : { kind }) } satisfies AddPhone);
  /** A phone's name or expiry (admins). */
  patchPhone = (id: string, body: PatchPhone) => this.rest.request<Phone>("PATCH", `/phones/${enc(id)}`, body);
  /** A new pairing code (admins; operators for one that never paired): the phone paired before
   *  is signed out at once. */
  newPhoneCode = (id: string) => this.rest.request<PhonePairing>("POST", `/phones/${enc(id)}/code`);
  /** Off, and kept (admins). */
  archivePhone = (id: string) => this.rest.request<Phone>("POST", `/phones/${enc(id)}/archive`);
  /** An archived phone on again, signed in as before (admins). */
  reactivatePhone = (id: string) => this.rest.request<Phone>("POST", `/phones/${enc(id)}/reactivate`);
  /** Gone from the site, and so from every program (admins). */
  removePhone = (id: string) => this.rest.request<void>("DELETE", `/phones/${enc(id)}`);

  /** The server's rolling pairing code (admins). */
  pairingCode = () => this.rest.get<SitePairingCode>("/site/pairing-code");
  /** The one-time codes still waiting (admins). */
  pairingCodes = () => this.rest.get<SitePairingCode[]>("/site/pairing-codes");
  /** Makes a one-time pairing code that gives `role` (admins). */
  mintPairingCode = (role: PcRole) => this.rest.request<SitePairingCode>("POST", "/site/pairing-codes", { role } satisfies MintPairingCode);
  /** Takes a one-time code back. */
  cancelPairingCode = (id: number) => this.rest.request<void>("DELETE", `/site/pairing-codes/${id}`);
  denyPairing = (id: string, body: DenyPairing = {}) => this.rest.request<void>("POST", `/site/pairings/${enc(id)}/deny`, body);

  apiKeys = () => this.rest.get<SiteApiKey[]>("/site/api-keys");
  revokeKey = (id: string) => this.rest.request<void>("DELETE", `/site/api-keys/${enc(id)}`);

  users = () => this.rest.get<SiteUser[]>("/site/users");
  putUser = (name: string, body: PutSiteUser, revision: string | null = null) =>
    this.rest.request<SiteUser>("PUT", `/site/users/${enc(name)}`, body, undefined, { ifMatch: revision });
  removeUser = (name: string) => this.rest.request<void>("DELETE", `/site/users/${enc(name)}`);

  audit = (n = 200) => this.rest.get<SiteAuditEntry[]>("/site/audit", { n });
  events = (n = 200) => this.rest.get<SiteEvent[]>("/site/events", { n });

  /** Finishes the site's setup: the access setup and the admin password (the setup wizard's
   *  last step; the holder, or the server machine). */
  finishSetup = (body: FinishSetup) => this.rest.request<SiteStatus>("POST", "/site/setup", body);
  /** This PC holds the setup now (admins; its holder went away). */
  takeOverSetup = () => this.rest.request<SiteStatus>("POST", "/site/setup/take-over", {});

  /** Remote access: its settings (never a token) and status (any paired PC). */
  remoteAccess = () => this.rest.get<RemoteAccess>("/site/remote-access");
  /** Changes remote access, the whole setting (admins; `If-Match` with the settings' revision):
   *  the Site Manager's part at once; new public addresses or a new router address start the
   *  site's link again (linked machines and apps reconnect within seconds). */
  putRemoteAccess = (body: RemoteAccessSettings, revision: string | null) =>
    this.rest.request<RemoteAccess>("PUT", "/site/remote-access", body, undefined, { ifMatch: revision });

  /** Cloud backup: its setting (never a sign-in) and each machine's copies (admins). */
  cloudBackup = () => this.rest.get<CloudBackup>("/site/cloud-backup");
  /** The whole setting (admins); `remote` only when it changes, with its sign-in. */
  putCloudBackup = (body: CloudBackupPut) => this.rest.request<CloudBackup>("PUT", "/site/cloud-backup", body);
  /** A copy now, here and on every machine (admins). */
  cloudBackupNow = () => this.rest.request<CloudBackup>("POST", "/site/cloud-backup/now", {});
  /** "Test my backup": the copies read back without restoring them, all or one job's / machine's; answers at once (`verify` follows it). */
  cloudBackupVerify = (body: CloudVerifyStart = {}) => this.rest.request<CloudBackup>("POST", "/site/cloud-backup/verify", body);
  /** The site's scheduled backups (admins). */
  putSiteBackups = (body: SiteBackupsPut) => this.rest.request<CloudBackup>("PUT", "/site/cloud-backup/site-backups", body);
  /** The media library in the cloud (admins): its setting and how it does. */
  cloudLibrary = () => this.rest.get<CloudLibrary>("/site/cloud-library");
  putCloudLibrary = (body: CloudLibraryPut) => this.rest.request<CloudLibrary>("PUT", "/site/cloud-library", body);
  /** Turned off and everything is back: the copies in the cloud deleted. */
  cloudLibraryDeleteCopies = () => this.rest.request<CloudLibrary>("POST", "/site/cloud-library/delete-copies", {});
  /** This server takes the place of the one its library came from. No undo. */
  cloudLibraryTakeOver = () => this.rest.request<CloudLibrary>("POST", "/site/cloud-library/take-over", {});

  /** The storage locations (admins), never a sign-in. */
  storage = () => this.rest.get<SiteStorage>("/site/storage");
  addLocation = (body: StorageAdd) => this.rest.request<StorageChanged>("POST", "/site/storage/locations", body);
  putLocation = (id: string, body: StorageChange) => this.rest.request<StorageChanged>("PUT", `/site/storage/locations/${encodeURIComponent(id)}`, body);
  removeLocation = (id: string) => this.rest.request<SiteStorage>("DELETE", `/site/storage/locations/${encodeURIComponent(id)}`);
  testLocation = (id: string) => this.rest.request<SiteStorage>("POST", `/site/storage/locations/${encodeURIComponent(id)}/test`, {});
  /** A Google Drive sign-in: Google's page, then the address the browser ended on. */
  driveStart = (body: StorageDriveStart = {}) => this.rest.request<StorageDriveUrl>("POST", "/site/storage/drive/start", body);
  driveFinish = (body: StorageDriveFinish) => this.rest.request<StorageChanged>("POST", "/site/storage/drive/finish", body);
  /** Uploads and downloads held, slowed or let go again. */
  storageAutoPause = (on: boolean) => this.rest.request<SiteStorage>("PUT", "/site/storage/auto-pause", { on });
  storageHold = (body: StorageHoldSet) => this.rest.request<SiteStorage>("PUT", "/site/storage/hold", body);
  /** Every location with its sign-in in one encrypted file. */
  storageRecovery = (passphrase: string) => this.rest.request<StorageRecoveryFile>("POST", "/site/storage/recovery", { passphrase });

  membership = () => this.rest.get<SiteMembership>("/site/membership");
  join = (body: JoinSite) => this.rest.request<SiteMembership>("POST", "/site/join", body);
  leave = () => this.rest.request<void>("POST", "/site/leave");
}
