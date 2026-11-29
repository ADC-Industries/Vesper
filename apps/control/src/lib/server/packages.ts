// Vesper packages and per-document version history (crates/protocol/README.md, "Vesper
// packages" and "Version history"). Packages: a whole collection (Export ▸ Back Up Codex…, a
// .vespercollection) or a playlist with what it uses (File ▸ Package Playlist…, a
// .vesperplaylist), made and imported on the Codex box; the import checks every file's SHA-256
// and shows a preview first. History: a presentation's or playlist's earlier versions, restored
// as a new change. Plain TypeScript over a RestClient, unit tested.

import type {
  ApplyPackage,
  CreatePackage,
  DocumentKind,
  DocumentVersion,
  DocumentVersionContent,
  DocumentVersions,
  HistorySettings,
  PackageImported,
  PackageInfo,
  PackagePreview,
  PackagePreviewItem,
  PackageSettings,
  SiteRole,
  UpdateHistorySettings,
  UpdatePackageSettings,
  VersionRestored,
} from "$protocol";
import { raw, type RawAuth } from "./codexBackups";
import type { RestClient } from "./rest";

const enc = encodeURIComponent;

/** File endings of packages. */
export const PACKAGE_ENDINGS = ["vespercollection", "vesperplaylist"];

export class PackagesClient {
  constructor(readonly rest: RestClient) {}

  /** Makes a package (a playlist's, or the whole collection's: the role `PackageSettings.backup` names). */
  create = (body: CreatePackage) => this.rest.request<PackageInfo>("POST", "/codex/packages", body);
  /** The made package's download URL (key in the query, as other downloads). */
  fileUrl = (id: string) => this.rest.url(`/codex/packages/${enc(id)}/file`, {}, true);
  /** The preview of an uploaded package against a collection. */
  preview = (id: string, collection?: string | null) =>
    this.rest.get<PackagePreview>(`/codex/package-imports/${enc(id)}`, collection ? { collection } : undefined);
  apply = (id: string, body: ApplyPackage) => this.rest.request<PackageImported>("POST", `/codex/package-imports/${enc(id)}/apply`, body);
  drop = (id: string) => this.rest.request<void>("DELETE", `/codex/package-imports/${enc(id)}`);

  /** Uploads a package (checked on the server: its preview). */
  async upload(file: Blob, auth: RawAuth): Promise<PackagePreview> {
    const res = await raw(this.rest, auth, "POST", "/codex/package-imports", file, "application/octet-stream");
    return (await res.json()) as PackagePreview;
  }

  /** Who may back up a collection and import packages (any paired client reads; admins change). */
  packageSettings = () => this.rest.get<PackageSettings>("/codex/package-settings");
  savePackageSettings = (body: UpdatePackageSettings) => this.rest.request<PackageSettings>("PUT", "/codex/package-settings", body);

  // Version history.
  versions = (kind: DocumentKind, id: string) => this.rest.get<DocumentVersions>(`/codex/history/${kind}/${enc(id)}`);
  version = (kind: DocumentKind, id: string, version: string) =>
    this.rest.get<DocumentVersionContent>(`/codex/history/${kind}/${enc(id)}/${enc(version)}`);
  restore = (kind: DocumentKind, id: string, version: string) =>
    this.rest.request<VersionRestored>("POST", `/codex/history/${kind}/${enc(id)}/${enc(version)}/restore`);
  historySettings = () => this.rest.get<HistorySettings>("/codex/history/settings");
  saveHistorySettings = (body: UpdateHistorySettings) => this.rest.request<HistorySettings>("PUT", "/codex/history/settings", body);
}

/** The server's default: operators and admins may do both. */
export const DEFAULT_PACKAGE_SETTINGS: PackageSettings = { backup: "operator", import: "operator" };

/** The choices for each rule (Settings ▸ Backup & import). */
export const PACKAGE_ROLE_CHOICES: { value: SiteRole; label: string }[] = [
  { value: "operator", label: "Operators and admins" },
  { value: "admin", label: "Admins only" },
];

const ROLE_RANK: Record<SiteRole, number> = { viewer: 0, operator: 1, admin: 2 };

/**
 * Why this user may not back up a collection or import a package (the menu item's and the
 * dialog's reason), or null. An unknown role (the site locked, nobody signed in, open access)
 * is not refused here: the package dialog asks for the PIN or a sign-in (state/packages), or
 * the server answers.
 */
export function packageRefusal(what: "backup" | "import", settings: PackageSettings | null, role: SiteRole | null | undefined): string | null {
  if (!role) return null;
  const need = (settings ?? DEFAULT_PACKAGE_SETTINGS)[what];
  if (ROLE_RANK[role] >= ROLE_RANK[need]) return null;
  const act = what === "backup" ? "back up the Codex" : "import Codex export files";
  return need === "admin" ? `Only the site's admins may ${act} (Settings ▸ Backup & import)` : `A site viewer may not ${act}`;
}

/** Who may do what, in a sentence (the package dialog's hint). */
export function packageRuleText(settings: PackageSettings | null): string {
  const s = settings ?? DEFAULT_PACKAGE_SETTINGS;
  const who = (r: SiteRole) => (r === "admin" ? "the site's admins" : "operators and admins");
  if (s.backup === s.import) return `Backing up the Codex and importing Codex export files: ${who(s.backup)}.`;
  return `Backing up the Codex: ${who(s.backup)}. Importing Codex export files: ${who(s.import)}.`;
}

/** What's wrong with a chosen package file, before it is sent (null: fine). */
export function packageProblem(name: string, size: number): string | null {
  const ext = name.includes(".") ? name.slice(name.lastIndexOf(".") + 1).toLowerCase() : "";
  if (ext === "vcodex") return "This is an encrypted Codex backup (.vcodex): restore it under Site Management ▸ Codex ▸ Import.";
  if (!PACKAGE_ENDINGS.includes(ext)) return "Choose a Codex export file (.vespercollection) or a playlist package (.vesperplaylist).";
  if (size <= 0) return "The file is empty.";
  return null;
}

/** "1.4 GB", "12.0 MB", "3 KB". */
export function bytesText(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  if (n >= 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(n / 1024))} KB`;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** The groups a preview lists, in order, with their labels. */
export const PREVIEW_GROUPS: { kind: DocumentKind; label: string }[] = [
  { kind: "playlistNode", label: "Playlists" },
  { kind: "presentation", label: "Presentations" },
  { kind: "library", label: "Libraries" },
  { kind: "theme", label: "Themes" },
  { kind: "mediaAsset", label: "Media" },
  { kind: "mediaBin", label: "Media bins" },
  { kind: "globalGroup", label: "Groups" },
  { kind: "timer", label: "Timers" },
  { kind: "message", label: "Messages" },
  { kind: "prop", label: "Props" },
  { kind: "stageLayout", label: "Stage layouts" },
];

/** The preview's items by group (empty groups left out), names sorted. */
export function previewGroups(items: PackagePreviewItem[]): { kind: DocumentKind; label: string; items: PackagePreviewItem[] }[] {
  return PREVIEW_GROUPS.map((g) => ({
    ...g,
    items: items.filter((i) => i.kind === g.kind).sort((a, b) => (a.name ?? "").localeCompare(b.name ?? "")),
  })).filter((g) => g.items.length > 0);
}

/** One line about a package: "Playlist “Sunday” from Main Campus: 3 presentations, 2 media files (14.2 MB)". */
export function previewSummary(p: PackagePreview): string {
  const m = p.manifest;
  const pres = m.documents.filter((d) => d.kind === "presentation").length;
  const what = m.kind === "playlist" ? `Playlist “${m.playlistName ?? "Playlist"}” from ${m.source.name}` : `The collection “${m.source.name}”`;
  const media = m.media.length ? `, ${plural(m.media.length, "media file")} (${bytesText(p.mediaBytes)})` : ", no media files";
  return `${what}: ${plural(pres, "presentation")}${media}`;
}

/** Counts of a preview's comparisons. */
export function comparisonCounts(items: PackagePreviewItem[]): { new: number; same: number; differs: number } {
  const c = { new: 0, same: 0, differs: 0 };
  for (const i of items) c[i.comparison] += 1;
  return c;
}

/** One line after an import. */
export function importedSummary(r: PackageImported): string {
  const parts = [`${plural(r.added, "item")} added`];
  if (r.replaced) parts.push(`${r.replaced} replaced`);
  if (r.kept) parts.push(`${r.kept} kept as they were`);
  if (r.same) parts.push(`${r.same} already there`);
  if (r.media) parts.push(plural(r.media, "media file"));
  return parts.join(", ") + ".";
}

/** "Today 14:05", "Yesterday 09:12", "12 Nov 2026 18:30" for a version's time. */
export function versionTime(iso: string, now = new Date()): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const hm = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 86_400_000);
  if (diff === 0) return `Today ${hm}`;
  if (diff === 1) return `Yesterday ${hm}`;
  return `${d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })} ${hm}`;
}

/** Who replaced a version ("server machine", a client's name, else "someone"). */
export function versionBy(v: DocumentVersion): string {
  return v.replacedBy.client || "someone";
}
