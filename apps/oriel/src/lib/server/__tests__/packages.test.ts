import { describe, expect, it, vi } from "vitest";
import type { PackageImported, PackagePreview } from "$protocol";
import { bytesText, classCounts, classCountsText, importedSummary, PackagesClient, sentSummary, packageProblem, packageRefusal, packageRuleText, previewGroups, previewSummary, versionTime } from "../packages";
import type { RestClient } from "@vesper/client";

function preview(kind: "playlist" | "collection"): PackagePreview {
  const doc = (k: PackagePreview["items"][number]["kind"], id: string, name: string) => ({ kind: k, id, name, path: `documents/${k}/${id}.json`, sha256: "a", size: 1 });
  return {
    id: "u1",
    manifest: {
      format: "vesper-package",
      version: 1,
      kind,
      createdAt: "2026-11-28T15:00:00Z",
      source: { id: "c1", name: "Main Campus", server: "", serverVersion: "" },
      ...(kind === "playlist" ? { playlist: "p1", playlistName: "Sunday" } : {}),
      documents: [doc("presentation", "s1", "Lanterns"), doc("presentation", "s2", "Amber"), doc("playlistNode", "p1", "Sunday")],
      media: [{ name: "a.png", path: "media/x/a.png", sha256: "x", size: 3 * 1024 * 1024, assets: ["m1"] }],
      missing: [],
    },
    mediaBytes: 3 * 1024 * 1024,
    items: [
      { kind: "presentation", id: "s1", name: "Lanterns", class: "conflict", defaultChoice: "keepExisting" },
      { kind: "presentation", id: "s2", name: "Amber", class: "new" },
      { kind: "playlistNode", id: "p1", name: "Sunday", class: "identical" },
    ],
  };
}

describe("packages", () => {
  it("refuses files that aren't packages before sending them", () => {
    expect(packageProblem("Main.vespercollection", 10)).toBeNull();
    expect(packageProblem("Sunday.VESPERPLAYLIST", 10)).toBeNull();
    expect(packageProblem("backup.vcodex", 10)).toMatch(/encrypted Codex backup/);
    expect(packageProblem("song.pptx", 10)).toMatch(/Choose a Codex export file/);
    expect(packageProblem("Sunday.vesperplaylist", 0)).toBe("The file is empty.");
  });

  it("summarises a preview, groups and counts its items", () => {
    expect(previewSummary(preview("playlist"))).toBe("Playlist “Sunday” from Main Campus: 2 presentations, 1 media file (3.0 MB)");
    expect(previewSummary(preview("collection"))).toMatch(/^The collection “Main Campus”: 2 presentations/);
    const groups = previewGroups(preview("playlist").items);
    expect(groups.map((g) => g.label)).toEqual(["Playlists", "Presentations"]);
    expect(groups[1]!.items.map((i) => i.name)).toEqual(["Amber", "Lanterns"]);
    const c = classCounts(preview("playlist").items);
    expect(c).toEqual({ new: 1, identical: 1, conflict: 1, sameName: 0, updated: 0, editedHere: 0, deletedHere: 0 });
    expect(classCountsText(c)).toBe("1 new, 1 already there, 1 different here");
    expect(classCountsText({ ...c, sameName: 2 })).toBe("1 new, 1 already there, 1 different here, 2 with a name used here");
  });

  it("says what an import did", () => {
    const r: PackageImported = { collection: "c", created: true, added: 1, replaced: 0, same: 2, kept: 1, keptBoth: 0, media: 3, updated: 0, keptHere: 0, notRestored: 0, skipped: [], mergedLibraries: [] };
    expect(importedSummary(r)).toBe("1 added, 2 already there, 1 kept as they were, 3 media files.");
    const sent = { ...r, added: 4, replaced: 1, keptBoth: 1, kept: 0 };
    expect(sentSummary(sent, "Sunday", "Hall", "Main")).toBe("Sent “Sunday” to Hall ▸ Main: 4 added, 2 already there, 1 replaced, 1 kept both");
    expect(bytesText(2 * 1024 ** 3)).toBe("2.0 GB");
  });

  it("names a version's day", () => {
    const now = new Date(2026, 10, 28, 15, 0);
    expect(versionTime(new Date(2026, 10, 28, 9, 5).toISOString(), now)).toMatch(/^Today /);
    expect(versionTime(new Date(2026, 10, 27, 9, 5).toISOString(), now)).toMatch(/^Yesterday /);
    expect(versionTime("not a date", now)).toBe("not a date");
  });

  it("calls the history and package routes", async () => {
    const request = vi.fn(async () => ({}));
    const get = vi.fn(async () => ({}));
    const rest = { request, get, url: (p: string) => `http://x/api/v1${p}?token=t` } as unknown as RestClient;
    const c = new PackagesClient(rest);
    await c.versions("presentation", "a b");
    expect(get).toHaveBeenLastCalledWith("/codex/history/presentation/a%20b");
    await c.restore("playlistNode", "p", "17");
    expect(request).toHaveBeenLastCalledWith("POST", "/codex/history/playlistNode/p/17/restore");
    await c.create({ playlist: "p" });
    expect(request).toHaveBeenLastCalledWith("POST", "/codex/packages", { playlist: "p" });
    await c.preview("u", "c");
    expect(get).toHaveBeenLastCalledWith("/codex/package-imports/u", { collection: "c" });
    expect(c.fileUrl("u")).toBe("http://x/api/v1/codex/packages/u/file?token=t");
    await c.have(["a".repeat(64)]);
    expect(request).toHaveBeenLastCalledWith("POST", "/codex/media/have", { sha256s: ["a".repeat(64)] });
    await c.apply("u", { collection: "c", decisions: [{ kind: "presentation", id: "s", choice: "keepBoth" }], conflicts: "replace" });
    expect(request).toHaveBeenLastCalledWith("POST", "/codex/package-imports/u/apply", {
      collection: "c",
      decisions: [{ kind: "presentation", id: "s", choice: "keepBoth" }],
      conflicts: "replace",
    });
  });
});

describe("package rules", () => {
  const admins = { backup: "admin", import: "admin" } as const;
  it("lets operators and admins do both by default, never a viewer", () => {
    for (const what of ["backup", "import"] as const) {
      expect(packageRefusal(what, null, "operator")).toBeNull();
      expect(packageRefusal(what, { backup: "operator", import: "operator" }, "admin")).toBeNull();
      expect(packageRefusal(what, null, "viewer")).toMatch(/viewer may not/);
    }
  });
  it("refuses an operator what the admin made admin-only, with where to change it", () => {
    expect(packageRefusal("backup", admins, "operator")).toBe("Only the site's admins may back up the Codex (Settings ▸ Backup & import)");
    expect(packageRefusal("import", { backup: "operator", import: "admin" }, "operator")).toMatch(/^Only the site's admins may import/);
    expect(packageRefusal("backup", { backup: "operator", import: "admin" }, "operator")).toBeNull();
    expect(packageRefusal("import", admins, "admin")).toBeNull();
  });
  it("leaves an unknown role to the server (it asks to unlock admin or sign in)", () => {
    expect(packageRefusal("backup", admins, undefined)).toBeNull();
    expect(packageRefusal("import", admins, null)).toBeNull();
  });
  it("says who may do what", () => {
    expect(packageRuleText(null)).toBe("Backing up the Codex and importing Codex export files: operators and admins.");
    expect(packageRuleText(admins)).toBe("Backing up the Codex and importing Codex export files: the site's admins.");
    expect(packageRuleText({ backup: "admin", import: "operator" })).toBe("Backing up the Codex: the site's admins. Importing Codex export files: operators and admins.");
  });
  it("reads and changes them", async () => {
    const get = vi.fn().mockResolvedValue({ backup: "operator", import: "operator" });
    const request = vi.fn().mockResolvedValue(admins);
    const c = new PackagesClient({ get, request } as unknown as RestClient);
    await c.packageSettings();
    expect(get).toHaveBeenLastCalledWith("/codex/package-settings");
    await c.savePackageSettings({ import: "admin" });
    expect(request).toHaveBeenLastCalledWith("PUT", "/codex/package-settings", { import: "admin" });
  });
});
